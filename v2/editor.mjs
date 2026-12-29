import * as monaco from "monaco-editor/editor/editor.api.js";
import "monaco-editor/languages/definitions/typescript/register.js";
import "monaco-editor/editor/contrib/suggest/browser/suggestController.js";
import "monaco-editor/editor/contrib/hover/browser/hoverContribution.js";
import "monaco-editor/editor/contrib/format/browser/formatActions.js";
import "monaco-editor/editor/contrib/find/browser/findController.js";
import { typescriptDefaults } from "monaco-editor/languages/features/typescript/register.js";
import { format } from "prettier/standalone";
import typescript from "prettier/plugins/typescript";
import estree from "prettier/plugins/estree";
self.MonacoEnvironment = {
  getWorker(_, label) {
    return new Worker(
      new URL(
        "generated/" +
          (["typescript", "javascript"].includes(label) ? "syntax" : "worker") +
          ".js",
        document.baseURI,
      ),
    );
  },
};
typescriptDefaults.addExtraLib(
  AUTOMATION_TYPES,
  "ts:site-runner/automation.d.ts",
);
const prettify = (source) =>
  format(source, { parser: "typescript", plugins: [typescript, estree] });
window.labEditor = (root, source) => {
  const editor = monaco.editor.create(root, {
    language: "typescript",
    value: source.value,
    automaticLayout: true,
    minimap: { enabled: false },
    fontSize: 13,
    lineNumbersMinChars: 3,
    tabSize: 2,
    scrollBeyondLastLine: false,
    theme: document.documentElement.dataset.theme === "dark" ? "vs-dark" : "vs",
  });
  const model = editor.getModel();
  editor.onDidChangeModelContent(() => {
    source.value = editor.getValue();
    source.oninput();
  });
  editor.focus();
  return {
    replace(value) {
      editor.pushUndoStop();
      editor.executeEdits("template", [
        { range: model.getFullModelRange(), text: value },
      ]);
      editor.pushUndoStop();
    },
    async format() {
      const revision = model.getVersionId(),
        text = await prettify(model.getValue());
      if (!model.isDisposed() && model.getVersionId() === revision)
        this.replace(text);
    },
    dispose() {
      editor.dispose();
      model.dispose();
    },
  };
};
