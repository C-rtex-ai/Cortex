(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const out = {};
  const p = (await inv("list_projects")).find((p) => p.name === "QA");
  const a = await inv("create_agent", { request: { display_name: "QA turn", project_id: p.project_id, runtime_id: "claude-code", config: { model: "haiku" }, interaction: "structured" } });
  const id = a.agent_id;
  let t = performance.now();
  out.start = (await inv("start_agent", { agentId: id })).state;
  out.start_ms = Math.round(performance.now() - t);
  t = performance.now();
  await inv("send_to_agent", { agentId: id, input: "Reply with exactly: OK" });
  let agent;
  for (let i = 0; i < 120; i++) {
    await sleep(500);
    agent = (await inv("list_agents")).find((x) => x.agent_id === id);
    if (agent.work?.turn === "idle" && i > 2) break;
  }
  out.turn_ms = Math.round(performance.now() - t);
  out.turn_state = agent.work;
  const output = await inv("agent_output", { agentId: id, after: null });
  out.output_tail = (output.lines ?? []).slice(-4).map((l) => l.text?.slice(0, 120));
  out.processes_after_turn = (await inv("list_processes")).map((x) => ({ pid: x.pid, kind: x.kind, state: x.state }));
  t = performance.now();
  out.stop = await inv("stop_agent", { agentId: id }).then((x) => x.state, (e) => e.code + ": " + e.message);
  out.stop_ms = Math.round(performance.now() - t);
  out.after_stop = [];
  for (const w of [0, 3000, 10000]) { await sleep(w); out.after_stop.push({ at: w, processes: (await inv("list_processes")).map((x) => ({ pid: x.pid, kind: x.kind, state: x.state, owner: x.owner })) }); }
  out.removed = await inv("remove_agent", { agentId: id }).then(() => true, (e) => e.code);
  return out;
})()
