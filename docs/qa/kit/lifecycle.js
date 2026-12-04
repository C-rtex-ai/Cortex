(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const err = (e) => ({ error: e?.code ?? String(e), message: e?.message });
  const out = { steps: [] };
  const step = async (name, fn) => {
    const t0 = performance.now();
    try { const v = await fn(); out.steps.push({ name, ms: Math.round(performance.now() - t0), ok: true, v }); return v; }
    catch (e) { out.steps.push({ name, ms: Math.round(performance.now() - t0), ok: false, v: err(e) }); return null; }
  };
  const brief = (p) => ({ pid: p.pid, image: (p.image_path ?? p.image ?? p.name ?? "").split(/[\\/]/).pop(), state: p.state, owner: p.owner?.agent_id ? "agent" : p.owner?.kind ?? JSON.stringify(p.owner ?? null).slice(0, 40), kind: p.kind });
  const root = window.__QA_ROOT;
  const mode = window.__QA_MODE;
  const projects = await inv("list_projects").catch(() => []);
  let project = projects.find((p) => p.name === "QA");
  if (!project) project = await step("create_project", () => inv("create_project", { request: { name: "QA", root_path: root } }));
  await step("create_project_bad_path", () => inv("create_project", { request: { name: "Bad", root_path: "Z:\\no\\such\\folder" } }));
  await step("create_project_empty_name", () => inv("create_project", { request: { name: "", root_path: root } }));
  await step("create_agent_unknown_runtime", () => inv("create_agent", { request: { display_name: "X", project_id: project.project_id ?? project.id, runtime_id: "nope", config: {} } }));
  const agent = await step("create_agent", () => inv("create_agent", { request: { display_name: `QA ${mode}`, project_id: project.project_id ?? project.id, runtime_id: "claude-code", config: { model: "haiku" }, interaction: mode } }));
  const id = agent?.agent_id ?? agent?.id;
  out.processes_before = (await inv("list_processes")).map(brief);
  await step("start_agent", async () => (await inv("start_agent", { agentId: id })).state);
  out.processes_ready = (await inv("list_processes")).map(brief);
  await step("remove_while_ready", () => inv("remove_agent", { agentId: id }));
  await step("start_again_while_ready", async () => (await inv("start_agent", { agentId: id })).state);
  await step("stop_agent", async () => (await inv("stop_agent", { agentId: id })).state);
  out.after_stop = [];
  for (const wait of [0, 2000, 5000, 10000, 20000]) {
    await sleep(wait);
    out.after_stop.push({ at_ms: wait, processes: (await inv("list_processes")).map(brief) });
  }
  await step("stop_again", async () => (await inv("stop_agent", { agentId: id })).state);
  await step("remove_agent", () => inv("remove_agent", { agentId: id }));
  out.agents_left = (await inv("list_agents")).map((a) => a.display_name);
  return out;
})()
