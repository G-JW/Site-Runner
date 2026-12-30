// Invoked only by --smoke --editor using an isolated database and blank preferences.
(async () => {
  let enabled = false;
  const el = (id) => document.getElementById(id);
  try {
    await el("newSiteDraft").onclick();
    if (!el("intake").open || !el("intakeId").value) throw Error("site intake");
    const scratch = (slot) => window.__TAURI__.core.invoke("scratch", { slot });
    const url = el("intakeForm").elements.namedItem("url");
    url.value = "https://example.invalid/";
    url.dispatchEvent(new Event("input", { bubbles: true }));
    if ((await scratch("intake"))?.site.url !== url.value)
      throw Error("intake recovery");
    el("closeIntake").click();
    await el("library").onclick();
    el("addTemplate").click();
    el("flowMode").click();
    el("addStep").click();
    const target = el("steps").querySelector("input");
    target.value = "Example";
    target.dispatchEvent(new Event("input", { bubbles: true }));
    if ((await scratch("template"))?.flow.steps[0].target !== "Example")
      throw Error("flow recovery");
    el("applyFlow").click();
    if (!el("source").value.includes("site-runner-flow:v1")) throw Error();
    el("source").value = "export default async function run(){return false}";
    await el("codeMode").onclick();
    if (!el("codeBox").querySelector(".monaco-editor")) throw Error();
    await el("formatCode").onclick();
    await el("codeMode").onclick();
    enabled =
      (await scratch("template"))?.item.script === el("source").value &&
      !el("source").hidden &&
      el("source").value.includes("return false;");
    el("discardTemplate").click();
    el("closeTemplates").click();
  } finally {
    await window.__TAURI__.core.invoke("action", {
      op: "editor_probe",
      enabled,
    });
  }
})();
