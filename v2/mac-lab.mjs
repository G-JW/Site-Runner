// Compatibility entry for local macOS builds.
if (process.platform !== "darwin") throw Error("macOS only");
await import("./package-lab.mjs");
