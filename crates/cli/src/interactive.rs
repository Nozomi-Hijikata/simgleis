use anyhow::Result;
use runtime::lanes::{Action, Owner, OwnerExt, Registry, Selector, Summary, dispatch::run};
use tokio::sync::watch;
pub async fn dispatch(op: Action, sel: Selector, abort: watch::Receiver<bool>) -> Result<bool> {
    if let Action::Diff {
        before,
        after: Some(after),
        options,
    } = &op
    {
        let report = visual::files(before, after, options)?;
        println!("{report}");
        return Ok(report["passed"] == true);
    }
    let live_diff = matches!(op, Action::Diff { .. });
    let mut op = op;
    if let Action::Type {
        text, stdin: true, ..
    } = &mut op
    {
        use std::io::Read;
        let mut s = String::new();
        std::io::stdin().take(1027).read_to_string(&mut s)?;
        if s.ends_with('\n') {
            s.pop();
            if s.ends_with('\r') {
                s.pop();
            }
        }
        *text = Some(s);
    }

    if let Action::Stats { limit, filter, .. } | Action::Trace { limit, filter } = &op {
        let report = match &op {
            Action::Stats {
                all_lanes, sort, ..
            } => Some(Summary {
                all_lanes: *all_lanes,
                sort: *sort,
            }),
            _ => None,
        };
        let history = Registry::open()
            .await?
            .history(sel.lane.as_deref(), *limit, filter, report)
            .await?;
        println!("{}", serde_json::to_string_pretty(&history)?);
        return Ok(true);
    }
    let owner = Owner::current(&sel)?;
    let name = owner.name(&sel)?;
    let output = if sel.on_error.is_none() && daemon::enabled(&op) {
        daemon::call(owner, &name, op, abort, false).await?
    } else {
        #[cfg(feature = "dashboard")]
        if let Action::Dashboard {
            port,
            view_only,
            stop,
        } = op
        {
            anyhow::ensure!(!stop, "dashboard --stop requires daemon mode");
            let reg = Registry::open().await?;
            reg.measure(
                &name,
                "cli",
                op.label(),
                dashboard::serve(reg.clone(), owner, port, view_only, abort, None),
            )
            .await?;
            return Ok(true);
        }
        run(
            &Registry::open().await?,
            owner,
            &name,
            op,
            abort,
            sel.on_error,
            "cli",
        )
        .await?
    };
    if !output.is_empty() {
        println!("{output}");
    }
    if live_diff {
        return Ok(serde_json::from_str::<serde_json::Value>(&output)?["passed"] == true);
    }
    Ok(true)
}
