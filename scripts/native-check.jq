# Summarize from raw samples. A failed or incomplete run is never a baseline.
def positive: type=="number" and isfinite and .>0;
def count: positive and floor==.;
def valid:
  .samples as $n |
  if .version==1 and .errors==0 and ($n|count and .>=5 and .<=100)
    and .matchedPairs==$n and (.pairs|type=="array" and length==$n)
    and ([.device,.host,.runtime,.xcode,.revision]|all(.[];type=="string" and length>0))
    and all(.pairs[];
      .adaptive.elements==.exhaustive.elements and .presence.probes==0 and
      (.exhaustive.probes|count and .<=600) and (.adaptive.probes|count)
      and .adaptive.probes <= .exhaustive.probes*0.65
      and all(.adaptive,.exhaustive,.presence;
        (.ms|positive) and (.walkMs|positive) and (.gridMs|type=="number" and .>=0)
        and (.elements|count)))
    and .live.verifiedTaps==$n and (.live.firstMs|positive)
    and (.live.rounds|type=="array" and length==$n)
    and all(.live.rounds[]; (.dispatchMs|positive) and .dispatchMs<=.frameMs
      and (.frameMs|positive) and .frameMs<=.verifiedMs and (.verifiedMs|positive)
      and (.attempts|count) and (.jpegBytes|count))
  then . else error("Invalid native benchmark or probe budget exceeded") end;
def stats:
  sort | length as $n |
  {min:.[0],p50:.[(($n*0.50|ceil)-1)],p95:.[(($n*0.95|ceil)-1)],max:.[-1]};
def metrics:
  {adaptiveMs:([.pairs[].adaptive.ms]|stats),exhaustiveMs:([.pairs[].exhaustive.ms]|stats),
   presenceMs:([.pairs[].presence.ms]|stats),walkMs:([.pairs[].adaptive.walkMs]|stats),
   gridMs:([.pairs[].adaptive.gridMs]|stats),probes:([.pairs[].adaptive.probes]|stats),
   dispatchMs:([.live.rounds[].dispatchMs]|stats),frameMs:([.live.rounds[].frameMs]|stats),
   verifiedMs:([.live.rounds[].verifiedMs]|stats)};
def config: [.host,.xcode,.runtime,.device,.samples];
map(valid) |
if length==1 then .[0]|metrics
elif length==2 and (.[0]|config)==(.[1]|config) then
  (.[0]|metrics) as $a | (.[1]|metrics) as $b |
  [$a|keys[] as $key | ("p50","p95") as $p |
   {metric:$key,percentile:$p,baseline:$a[$key][$p],candidate:$b[$key][$p]} |
   . + {regression:(if $key=="probes" then .candidate>.baseline
                    else .candidate>(.baseline*1.2+5) end)}] |
  if any(.[];.regression) then error("Native regressions: \(map(select(.regression)))") else . end
else error("Expected one report or two matching native configurations") end
