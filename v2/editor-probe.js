// Invoked only by --smoke --editor using an isolated database and blank preferences.
(async () => {
  let enabled = false;
  const el = (id) => document.getElementById(id);
  try {
    await el("library").onclick();
    el("addTemplate").click();
    el("source").value = "export default async function run(){return false}";
    await el("codeMode").onclick();
    if (!el("codeBox").querySelector(".monaco-editor")) throw Error();
    await el("formatCode").onclick();
    await el("codeMode").onclick();
    enabled =
      !el("source").hidden && el("source").value.includes("return false;");
    el("discardTemplate").click();
    el("closeTemplates").click();
  } finally {
    await window.__TAURI__.core.invoke("action", {
      op: "editor_probe",
      enabled,
    });
  }
})();
