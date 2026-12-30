// Generate plain text only. No shell, registration or filesystem calls.
const sh = (s) => "'" + s.replaceAll("'", "'\\''") + "'";
const ps = (s) => "'" + s.replaceAll("'", "''") + "'";
const win = (s) =>
  '"' + s.replace(/(\\*)"/g, '$1$1\\"').replace(/(\\+)$/g, "$1$1") + '"';
const xml = (s) =>
  s.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
const unit = (s) =>
  '"' +
  s
    .replaceAll("\\", "\\\\")
    .replaceAll('"', '\\"')
    .replaceAll("%", "%%")
    .replaceAll("$", "$$$$") +
  '"';
export function guide({ platform, executable, userData, time, scope, target }) {
  if (
    !/^([01]\d|2[0-3]):[0-5]\d$/.test(time) ||
    !["due", "all", "site", "folder"].includes(scope)
  )
    throw Error("input");
  const specific = scope === "site" || scope === "folder";
  const args = [
    executable,
    "--run-" + scope,
    ...(specific ? [target] : []),
    "--user-data",
    userData,
    "--headless",
  ];
  if (
    args.some(
      (s) => typeof s !== "string" || !s.trim() || /[\x00-\x1f\x7f]/.test(s),
    ) ||
    (platform === "windows" && args.some((s) => /[‘’‚‛]/.test(s))) ||
    (specific && target.startsWith("--"))
  )
    throw Error("argument");
  const list = [executable, "--list-sites", "--user-data", userData];
  const command = (a) =>
    platform === "windows" ? "& " + a.map(ps).join(" ") : a.map(sh).join(" ");
  const result = { list: command(list), run: command(args) };
  const [hour, minute] = time.split(":").map(Number);
  if (platform === "windows") {
    const name = "'Site Runner Lab Daily'";
    return {
      ...result,
      install: [
        "$action = New-ScheduledTaskAction -Execute " +
          ps(executable) +
          " -Argument " +
          ps(args.slice(1).map(win).join(" ")),
        "$trigger = New-ScheduledTaskTrigger -Daily -At " + ps(time),
        "$principal = New-ScheduledTaskPrincipal -UserId ([System.Security.Principal.WindowsIdentity]::GetCurrent().Name) -LogonType Interactive",
        "$settings = New-ScheduledTaskSettingsSet -MultipleInstances IgnoreNew -StartWhenAvailable",
        "Register-ScheduledTask -TaskName " +
          name +
          " -Action $action -Trigger $trigger -Principal $principal -Settings $settings",
      ].join("\n"),
      inspect: "Get-ScheduledTaskInfo -TaskName " + name,
      disable: "Disable-ScheduledTask -TaskName " + name,
      remove: "Unregister-ScheduledTask -TaskName " + name,
    };
  }
  if (platform === "macos") {
    const id = "com.siterunner.lab.daily",
      file = '"$HOME/Library/LaunchAgents/' + id + '.plist"';
    return {
      ...result,
      install: [
        "(set -euC",
        'mkdir -p "$HOME/Library/LaunchAgents"',
        "cat > " + file + " <<'LAB_PLIST'",
        '<plist version="1.0"><dict><key>Label</key><string>' +
          id +
          "</string>",
        "<key>ProgramArguments</key><array>",
        ...args.map((arg) => "<string>" + xml(arg) + "</string>"),
        "</array><key>StartCalendarInterval</key><dict><key>Hour</key><integer>" +
          hour +
          "</integer><key>Minute</key><integer>" +
          minute +
          "</integer></dict></dict></plist>",
        "LAB_PLIST",
        "plutil -lint " + file,
        'launchctl bootstrap "gui/$(id -u)" ' + file,
        ")",
      ].join("\n"),
      inspect: 'launchctl print "gui/$(id -u)/' + id + '"',
      disable: 'launchctl bootout "gui/$(id -u)" ' + file,
      remove: "rm -i " + file,
    };
  }
  if (platform !== "linux") throw Error("platform");
  const id = "site-runner-lab-daily",
    dir = '"$HOME/.config/systemd/user"',
    file = dir + "/" + id;
  return {
    ...result,
    install: [
      "(set -euC",
      "mkdir -p " + dir,
      "cat > " + file + ".service <<'LAB_SERVICE'",
      "[Service]",
      "Type=oneshot",
      "ExecStart=" + args.map(unit).join(" "),
      "LAB_SERVICE",
      "cat > " + file + ".timer <<'LAB_TIMER'",
      "[Timer]",
      "OnCalendar=*-*-* " + time + ":00",
      "AccuracySec=1s",
      "Persistent=true",
      "[Install]",
      "WantedBy=timers.target",
      "LAB_TIMER",
      "systemctl --user daemon-reload",
      "systemctl --user enable --now " + id + ".timer",
      ")",
    ].join("\n"),
    inspect: "systemctl --user status " + id + ".timer",
    disable: "systemctl --user disable --now " + id + ".timer",
    remove:
      "rm -i " +
      file +
      ".service " +
      file +
      ".timer\nsystemctl --user daemon-reload",
  };
}
