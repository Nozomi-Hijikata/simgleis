use super::{
    journal::{Record, Run},
    plan::{Lane, Plan, Step},
};
use anyhow::{Context, Result, bail, ensure};
use driver::{DeviceDriver, NORMAL};
use runtime::backend::Session;
use serde::Serialize;
use serde_json::{Value, json};
use serve_sim::{run, sim};
use std::{fs, path::Path, sync::Arc, time::Instant};
use store::atomic;
use tokio::{sync::watch, task::JoinSet};
use uuid::Uuid;

pub async fn preflight(p: &Plan) -> Result<()> {
    ensure!(p.app.is_dir(), "missing Simulator app: {}", p.app.display());
    let plist = p.app.join("Info.plist");
    let bundle = run(
        "plutil",
        &[
            "-extract",
            "CFBundleIdentifier",
            "raw",
            "-o",
            "-",
            plist.to_str().context("invalid app path")?,
        ],
        NORMAL,
    )
    .await?;
    ensure!(
        bundle == p.bundle_id,
        "expected {}, found {bundle}",
        p.bundle_id
    );
    for (kind, id) in [("devicetypes", &p.device_type), ("runtimes", &p.runtime)] {
        let list: Value = serde_json::from_str(&sim(&["list", kind, "--json"]).await?)?;
        ensure!(
            list[kind]
                .as_array()
                .context("invalid simctl list")?
                .iter()
                .any(|v| v["identifier"] == *id && v["isAvailable"] != false),
            "unavailable {kind}: {id}"
        );
    }
    if let Some(profile) = &p.slim_profile {
        let data: Value =
            serde_json::from_slice(&fs::read(profile).context("reading slimProfile")?)?;
        ensure!(data.is_object(), "slimProfile must be a JSON object");
        run("simslim", &["--help"], NORMAL)
            .await
            .context("install simslim or omit slimProfile")?;
    }
    if p.lanes.iter().any(Lane::input) {
        match runtime::backend::native()? {
            Some(native::Mode::Ffi) => native::check_ffi()?,
            Some(native::Mode::Ipc) => {
                ensure!(
                    run(native::PROGRAM, &["--version"], NORMAL).await? == "simgleis-native 1",
                    "unsupported native driver"
                );
            }
            None => {
                run("serve-sim", &["--version"], NORMAL)
                    .await
                    .context("install serve-sim for tap and waitFor")?;
            }
        }
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    name: String,
    udid: Option<String>,
    status: &'static str,
    started_ms: Option<u128>,
    duration_ms: u128,
    error: Option<Value>,
    screenshots: Vec<String>,
    cleanup: &'static str,
    cleanup_error: Option<String>,
    #[serde(skip)]
    step: Option<usize>,
}
impl Outcome {
    fn queued(l: &Lane) -> Self {
        Self {
            name: l.name.clone(),
            udid: None,
            status: "cancelled",
            started_ms: None,
            duration_ms: 0,
            error: None,
            screenshots: vec![],
            cleanup: "unneeded",
            cleanup_error: None,
            step: None,
        }
    }
}

async fn execute(
    p: &Plan,
    l: &Lane,
    dir: &Path,
    out: &mut Outcome,
    helper: &mut Option<Session>,
) -> Result<()> {
    let id = out.udid.as_deref().context("missing UDID")?;
    sim(&["boot", id]).await?;
    sim(&["bootstatus", id]).await?;
    if let Some(profile) = &p.slim_profile {
        let file = profile.to_str().context("invalid slimProfile path")?;
        run(
            "simslim",
            &["on", id, "--no-reboot", "--profile", file],
            std::time::Duration::from_secs(120),
        )
        .await?;
        run("simslim", &["verify", id, "--profile", file], NORMAL).await?;
        if !p.requires.is_empty() {
            run(
                "simslim",
                &["doctor", id, "--requires", &p.requires.join(",")],
                NORMAL,
            )
            .await?;
        }
    }
    sim(&["install", id, p.app.to_str().context("invalid app path")?]).await?;
    if l.input() {
        runtime::backend::prepare_input(id, true).await?;
    }
    let mut launch = vec!["launch", id, &p.bundle_id];
    launch.extend(l.launch_args.iter().map(String::as_str));
    sim(&launch).await?;
    if l.input() {
        *helper = Some(Session::start(id, dir).await?);
    }
    for (i, step) in l.steps.iter().enumerate() {
        out.step = Some(i + 1);
        eprintln!("[{}] step {}/{}", l.name, i + 1, l.steps.len());
        match step {
            Step::Signal(name) => p.sync.signal(name),
            Step::Await(name) => p.sync.wait(name).await?,
            Step::Barrier(name) => p.sync.arrive(name).await?,
            Step::WaitFor(s) => {
                helper
                    .as_mut()
                    .context("missing helper")?
                    .wait_for(s)
                    .await?;
            }
            Step::Tap(xy) => helper.as_mut().context("missing helper")?.tap(*xy).await?,
            Step::Screenshot(name) => {
                let file = dir.join(format!("{name}.png"));
                sim(&[
                    "io",
                    id,
                    "screenshot",
                    "--type=png",
                    file.to_str().context("invalid path")?,
                ])
                .await?;
                ensure!(
                    fs::read(&file)?.starts_with(b"\x89PNG\r\n\x1a\n"),
                    "invalid PNG"
                );
                out.screenshots.push(format!("{}/{name}.png", l.name));
            }
        }
    }
    Ok(())
}

async fn worker(
    p: &Plan,
    l: &Lane,
    r: &Run,
    epoch: Instant,
    mut abort: watch::Receiver<bool>,
) -> Outcome {
    let mut out = Outcome::queued(l);
    let synchronized = l.synchronized();
    let mut failed = p.sync.failed.subscribe();
    if *abort.borrow() || (synchronized && *failed.borrow()) {
        return out;
    }
    let start = Instant::now();
    out.started_ms = Some(start.duration_since(epoch).as_millis());
    let dir = r.root.join(&l.name);
    let path = r.journal(&l.name);
    let mut record = Record::new(&r.id, &l.name);
    let mut helper = None;
    let mut attempted = false;
    let mut peer_failed = false;
    let work: Result<()> = async {
        fs::create_dir(&dir)?;
        atomic::write(&path, &record)?;
        eprintln!("[{}] creating {}", l.name, record.device);
        // Never cancel create between dispatch and journaling the returned ID.
        attempted = true;
        let id = sim(&["create", &record.device, &p.device_type, &p.runtime]).await?;
        Uuid::parse_str(&id).context("invalid simctl create output")?;
        record.udid = Some(id.clone());
        out.udid = Some(id);
        atomic::write(&path, &record)?;
        tokio::select! {
            biased;
            _=abort.wait_for(|v|*v)=>bail!("interrupted"),
            _=failed.wait_for(|v|*v), if synchronized=>{peer_failed=true; bail!("synchronized peer failed")},
            result=execute(p,l,&dir,&mut out,&mut helper)=>result,
        }
    }
    .await;
    match work {
        Ok(()) => out.status = "passed",
        Err(err) => {
            let message = format!("{err:#}");
            eprintln!("[{}] {message}", l.name);
            if peer_failed {
                out.error = Some(json!({"code":"peer_failed","step":out.step}));
            } else if !*abort.borrow() {
                if synchronized {
                    p.sync.failed.send_replace(true);
                }
                out.status = "failed";
                out.error = Some(if let Some(id) = message.strip_prefix("wait_timeout: ") {
                    json!({"code":"wait_timeout","step":out.step,"identifier":id})
                } else {
                    json!({"code":"operation_failed","step":out.step,"message":message})
                });
            }
        }
    }
    if let Some(h) = helper {
        h.stop().await;
    }
    if attempted {
        out.cleanup = match record.cleanup(&path).await {
            Ok(()) => "passed",
            Err(e) => {
                eprintln!("[{}] cleanup: {e:#}", l.name);
                out.cleanup_error = Some(format!("{e:#}"));
                "failed"
            }
        };
    }
    out.duration_ms = start.elapsed().as_millis();
    out
}

pub async fn schedule(
    p: Plan,
    jobs: usize,
    output: &Path,
    abort: watch::Receiver<bool>,
) -> Result<bool> {
    let reservation = runtime::capacity::Batch::reserve(jobs.min(p.lanes.len())).await?;
    let jobs = reservation.slots();
    let participants = p.lanes.iter().filter(|l| l.synchronized()).count();
    ensure!(
        participants <= jobs,
        "synchronized lanes need {participants} concurrent jobs, admitted {jobs}"
    );
    // Start communicating lanes together. Reports retain declaration order.
    let mut order: Vec<_> = (0..p.lanes.len()).collect();
    order.sort_by_key(|&i| !p.lanes[i].synchronized());
    eprintln!("Admitted {jobs} worker(s)");
    let p = Arc::new(p);
    let r = Arc::new(Run::create(output)?);
    eprintln!("Run {}", r.root.display());
    let mut results: Vec<_> = p.lanes.iter().map(Outcome::queued).collect();
    let mut pending = JoinSet::new();
    let epoch = Instant::now();
    let mut next = 0;
    let mut crashed = false;
    loop {
        while next < results.len() && pending.len() < jobs && !*abort.borrow() && !crashed {
            let (p, r, signal, i) = (p.clone(), r.clone(), abort.clone(), order[next]);
            pending.spawn(async move { (i, worker(&p, &p.lanes[i], &r, epoch, signal).await) });
            next += 1;
        }
        match pending.join_next().await {
            Some(Ok((i, out))) => results[i] = out,
            Some(Err(e)) => {
                eprintln!("worker failed: {e}");
                p.sync.failed.send_replace(true);
                crashed = true;
            }
            None => break,
        }
    }
    let report = r.root.join("report.json");
    atomic::write(
        &report,
        &json!({"version":1,"runId":r.id,"lanes":results,"slimProfile":p.slim_profile,"requires":p.requires}),
    )?;
    for lane in &results {
        println!(
            "{}  {}  cleanup={}  {}",
            lane.name,
            lane.status,
            lane.cleanup,
            lane.screenshots.join(" ")
        );
    }
    println!("Report  {}", report.display());
    ensure!(!crashed, "worker crashed, inspect run journal");
    Ok(results
        .iter()
        .all(|l| l.status == "passed" && l.cleanup != "failed"))
}
