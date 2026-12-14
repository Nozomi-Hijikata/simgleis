import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";

const read = (file: string) => readFileSync(file, "utf8");
const files = ["README.md", ...new Bun.Glob("docs/**/*.md").scanSync(".")];
const prose = (file: string) => read(file).replace(/```[\s\S]*?```/g, "");
for (const file of files) {
  for (const [, link] of prose(file).matchAll(/\]\(([^)\s]+)\)/g)) {
    if (/^[a-z]+:/i.test(link)) continue;
    const [path, anchor] = link.split("#");
    const target = path ? resolve(dirname(file), path) : file;
    assert(existsSync(target), file + " missing " + link);
    if (anchor && target.endsWith(".md")) {
      const headings = Array.from(prose(target).matchAll(/^#+ (.+)$/gm), (m) =>
        m[1]
          .toLowerCase()
          .replace(/[^\w -]/g, "")
          .replaceAll(" ", "-"),
      );
      assert(headings.includes(anchor), file + " missing " + link);
    }
  }
}

const doc = read("docs/mcp.md");
const block = (language: string, index = 1) => {
  const match = doc.split("```" + language + "\n")[index];
  assert(match, language);
  return match.split("\n```")[0];
};
const codex = Bun.TOML.parse(block("toml")) as {
  mcp_servers: { simgleis: { args: string[] } };
};
const cursor = JSON.parse(block("json")).mcpServers.simgleis;
assert.deepEqual(codex.mcp_servers.simgleis, {
  ...cursor,
  cwd: "/Users/me/code/store",
});
assert.deepEqual(cursor.args, ["mcp", "--agent", "buyer"]);
const run = (args: string[], input = "") => {
  const result = Bun.spawnSync([process.argv[2], ...args], {
    stdin: Buffer.from(input),
  });
  assert.equal(result.exitCode, 0, result.stderr.toString());
  return result.stdout.toString();
};
const handshake = block("sh").split("\n").slice(1, -1);
assert.deepEqual(
  handshake.map((line) => JSON.parse(line).method),
  [
    "initialize",
    "notifications/initialized",
    "tools/list",
    "resources/list",
    "prompts/list",
  ],
);
const prompt = block("json", 2);
assert.equal(JSON.parse(prompt).method, "prompts/get");
const discover = (extra: string[] = []) =>
  run(cursor.args, [...handshake, ...extra, ""].join("\n"))
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line));
const replies = discover();
assert.deepEqual(
  replies.map((r) => r.id),
  [1, 2, 3, 4],
);
const [, tools, resources, prompts] = replies.map((r) => r.result);
const examples = new Map(
  Array.from(doc.matchAll(/^\| `(\w+)` \| `(\{.*?\})` \|/gm), (m) => [
    m[1],
    JSON.parse(m[2]),
  ]),
);
assert.equal(examples.size, tools.tools.length);
const checkArgs = (name: string, args: Record<string, unknown>) => {
  const { inputSchema } = tools.tools.find(
    (t: { name: string }) => t.name === name,
  );
  for (const key of inputSchema.required)
    assert(Object.hasOwn(args, key), name + " missing " + key);
  for (const [key, value] of Object.entries(args)) {
    const schema = inputSchema.properties[key];
    assert(schema, name + " unknown " + key);
    if (schema.type === "integer") {
      assert(typeof value === "number" && Number.isSafeInteger(value));
      assert(value >= schema.minimum && value <= schema.maximum);
    } else {
      assert.equal(
        Array.isArray(value) ? "array" : typeof value,
        schema.type,
        name + " " + key,
      );
    }
    if (schema.enum) assert(schema.enum.includes(value), name + " " + key);
  }
};
for (const { name } of tools.tools) {
  const args = examples.get(name);
  assert(args, name);
  checkArgs(name, args);
}
const calls = [
  ...read("docs/guides/observe.md").matchAll(/^```json\n(.*)\n```$/gm),
];
assert.equal(calls.length, 3);
for (const [, line] of calls) {
  const call = JSON.parse(line);
  checkArgs(call.name, call.arguments);
}
const requests = resources.resources.map(
  ({ uri }: { uri: string }, i: number) =>
    JSON.stringify({
      jsonrpc: "2.0",
      id: i + 6,
      method: "resources/read",
      params: { uri },
    }),
);
const results = discover([...requests, prompt]).slice(4);
assert.equal(results.pop().result.messages[0].role, "user");
assert.equal(results.length, 4);
for (const [i, { name, uri }] of resources.resources.entries()) {
  assert(doc.includes(uri));
  const text = read("docs/guides/" + name + ".md");
  assert.equal(results[i].result.contents[0].text, text);
  assert.equal(run(["guide", name]), text);
}
assert.deepEqual(prompts.prompts.map((p: { name: string }) => p.name).sort(), [
  "recover_lane",
  "verify_tap",
]);
console.log(
  "Verified documentation links, MCP discovery, tool examples, prompts and offline guides.",
);
