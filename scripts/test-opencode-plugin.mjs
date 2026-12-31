import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";

const states = [];
globalThis.chyronTest = {
	execFile: (_command, [, state]) => states.push(state),
	Plugin: { define: (plugin) => plugin },
};
process.env.TMUX_PANE = "%1";

const source = stripTypeScriptTypes(
	readFileSync(new URL("../integrations/opencode/tmux.ts", import.meta.url), "utf8"),
)
	.replace('import { execFile } from "node:child_process";', "const { execFile } = globalThis.chyronTest;")
	.replace('import { Plugin } from "@opencode/plugin/tui";', "const { Plugin } = globalThis.chyronTest;");
const { default: plugin } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

let emit;
const cleanup = plugin.setup({
	data: {
		listen(handler) {
			emit = (type, data) => handler({ details: { type, data } });
			return () => {};
		},
	},
	ui: { router: { current: () => ({ type: "session", sessionID: "mine" }) } },
});
emit("session.execution.started", { sessionID: "mine" });
emit("session.execution.succeeded", { sessionID: "other-window" });
emit("permission.asked", { sessionID: "mine" });
emit("permission.replied", { sessionID: "mine" });
emit("form.created", { form: { sessionID: "mine" } });
emit("form.replied", { sessionID: "mine" });
emit("session.execution.succeeded", { sessionID: "mine" });
emit("session.execution.failed", { sessionID: "mine" });
emit("session.execution.interrupted", { sessionID: "mine" });
cleanup();
assert.deepEqual(states, [
	"working",
	"blocked",
	"working",
	"blocked",
	"working",
	"done",
	"done",
	"clear",
	"clear",
]);
