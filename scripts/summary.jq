include "benchmark";
map(validate) |
if length == 0 or any(.[]; has("runCount")) or
   (map([configuration,.driver,.host,.revision]) | unique | length) != 1
then error("Use individual reports from the same revision, driver, host and configuration") else . end |
if (map([.lanes[].name] | sort) | unique | length) != length
then error("Repeated benchmark run") else . end |
. as $runs | .[0] |
del(.recordedAt) |
.runCount = ($runs | length) |
.lanesPerRun = (.lanes | length) |
.runs = ($runs | map({recordedAt} + summary)) |
.lanes = [$runs[].lanes[]] |
.warmSamples = (.samples * (.lanes | length)) |
.summary = summary
