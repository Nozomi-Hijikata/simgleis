def compatible: [.backend,.profiled,.runtime, .device, .samples, (.lanes | length)];
def percentile($p):
  sort | .[((length * $p | ceil) - 1)];
def summary:
  if (.samples < 1 or (.lanes | length) < 1 or
      any(.lanes[]; (.warmMs | length) != .verifiedTaps - 1 or .verifiedTaps < 2) or
      ([.lanes[].warmMs | length] | unique) != [.samples])
  then error("Incomplete benchmark report") else . end |
  [.lanes[].warmMs[]] as $warm |
  {firstP50Ms: ([.lanes[].firstMs] | percentile(0.5)),
   warmP50Ms: ($warm | percentile(0.5)), warmP95Ms: ($warm | percentile(0.95))};
if length != 2 or (.[0]|compatible) != (.[1]|compatible)
then error("Expected two reports with matching backend, profiling mode, runtime, device, lane count and sample count") else . end |
(.[0]|summary) as $a | (.[1]|summary) as $b |
[$a | keys[] as $k | {metric:$k,baseline:$a[$k],candidate:$b[$k],
  deltaMs:($b[$k]-$a[$k]),
  deltaPercent:(if $a[$k]==0 then null else ((($b[$k]/$a[$k]-1)*1000|round)/10) end)}]
