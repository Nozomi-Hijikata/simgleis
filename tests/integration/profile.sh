#!/usr/bin/env bash
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
export PATH="$tmp:$PATH"
cat > double <<'SH'
#!/usr/bin/env bash
set -euo pipefail
case $(basename "$0") in
    uname) echo "$platform" ;;
    cargo) [[ $* == 'build --locked --profile profiling --target-dir target' ]] ;;
    perf)
        [[ $platform == Linux ]] || exit 1
        case $1 in
            script) if [[ -z ${empty:-} ]]; then echo sample; fi ;;
            report) [[ $2 == --stdio && $3 == -i && $4 == */perf.data ]] ;;
            record)
                [[ $2 == --event && $3 == cpu-clock:u && $4 == --freq && $5 == 321 && $6 == --call-graph && $7 == dwarf && $8 == --output ]] || exit 1
                printf sample >"$9"
                shift 10
                [[ $1 == target/profiling/simgleis && $2 == check && $3 == "sample plan.json" ]] ;;
            *) exit 1 ;;
        esac ;;
    samply)
        [[ $platform == Darwin ]] || exit 1
        case $1 in
            load) [[ $2 == */profile.json.gz ]] ;;
            record)
                [[ $2 == --save-only && $3 == --rate && $4 == 321 && $5 == --output ]] || exit 1
                printf sample >"$6"
                [[ $7 == target/profiling/simgleis && $8 == check && $9 == "sample plan.json" ]] ;;
            *) exit 1 ;;
        esac ;;
esac
SH
chmod +x double
for command in uname cargo perf samply; do ln -s double "$command"; done
export SIMGLEIS_PROFILE_HZ=321
for platform in Darwin Linux; do
    export platform
    mkdir "$platform"
    (
        cd "$platform"
        bash "$repo/scripts/profile.sh" record check "sample plan.json"
        bash "$repo/scripts/profile.sh" report build/profile.*
    )
done
if empty=1 bash "$repo/scripts/profile.sh" record check "sample plan.json" 2>err; then exit 1; fi
grep -q 'No perf samples' err
echo 'Profiler checks passed'
