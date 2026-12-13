# Each report contributes the same number of lanes per run and samples per lane.
def configuration:
  [(.tapMs // 40), .backend, .profiled, .runtime, .device, .samples, (.lanes | length), (.runCount // 1)];
def timing: type == "number" and isfinite and . >= 0;
def validate:
  .samples as $n |
  if (($n | timing) and $n > 0 and ($n|floor) == $n and
      (.lanes | type == "array" and length > 0) and
      all(.lanes[];
          (.firstMs | timing) and .verifiedTaps == $n+1 and
          (.warmMs | type == "array" and length == $n and all(.[]; timing))))
  then . else error("Incomplete benchmark report") end;
def percentile($p):
  sort | .[((length * $p | ceil) - 1)];
def summary:
  [.lanes[].warmMs[]] as $warm |
  {firstP50Ms: ([.lanes[].firstMs] | percentile(0.5)),
   warmP50Ms: ($warm | percentile(0.5)), warmP95Ms: ($warm | percentile(0.95))};
