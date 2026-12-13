include "benchmark";
map(validate) |
if length != 2 or (.[0]|configuration) != (.[1]|configuration)
then error("Expected two reports with matching backend, profiling mode, runtime, device, lane count, run count and sample count") else . end |
(.[0]|summary) as $a | (.[1]|summary) as $b |
[$a | keys[] as $k | {metric:$k,baseline:$a[$k],candidate:$b[$k],
  deltaMs:($b[$k]-$a[$k]),
  deltaPercent:(if $a[$k]==0 then null else ((($b[$k]/$a[$k]-1)*1000|round)/10) end)}]
