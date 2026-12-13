# QckPad installation

Setup installs the same executable included in the portable ZIP. It validates the
installed file's SHA-256 before offering completion actions. The build script pins
and verifies the portable Inno Setup compiler and checks the application's version,
product identity and direct DLL imports. It does not install build tools globally.

## Scope and ownership

| Choice | Default destination | Registration and shortcuts |
| --- | --- | --- |
| Just for me | `%LOCALAPPDATA%\qck\QckPad` | Current user's registry and Start menu |
| All users | `%ProgramFiles%\qck\QckPad` | Machine registry and shared Start menu |

Inno Setup owns elevation, tracked setup completion, rollback and uninstall. The
normal app is launched as the original user. Uninstall removes owned executable,
shortcut and application registration entries, while preserving application
settings and recovery journals. Optional pin import is unchecked and only offered
for per-user installs, avoiding writes to another administrator's preferences.

## Choose QckPad instead of Notepad

Setup registers QckPad's capabilities for text and Markdown files, then offers to
open Windows Settings. On supported Windows 11 versions this opens the app's own
page using `registeredAppUser` or `registeredAppMachine`, matching the selected
scope. Older Windows versions can open the general Default apps page instead.
The user chooses associations in Windows. Setup does not edit protected UserChoice
values, redirect system executables or uninstall Microsoft Notepad.

Sources checked for this design:

- Microsoft, [Launch the Default Apps settings page](https://learn.microsoft.com/en-us/windows/apps/develop/launch/launch-default-apps-settings).
- Microsoft, [Default Programs](https://learn.microsoft.com/en-us/windows/win32/shell/default-programs), including application capabilities and registration.
- Inno Setup, [Administrative and non-administrative install mode](https://jrsoftware.org/inno-setup/documentation/topic_admininstallmode.htm), including HKA mapping and the warning against elevated per-user writes.
- Inno Setup, [ExecAsOriginalUser](https://jrsoftware.org/ishelp/topic_isxfunc_execasoriginaluser.htm).
- Chinese engineering discussion, [使 Inno Setup 打包出的安装程序以管理员身份运行](https://www.cnblogs.com/xwgli/p/5314427.html), distinguishes required elevation from inherited launch privileges. This is older community guidance; current Inno and Microsoft documentation determine the implementation.

## Validation

`Installer checks` builds both assets on a disposable Windows runner, then runs
silent installation, reinstallation, installed-app launch and uninstallation for
both scopes. It checks executable hashes, expected destinations, quoted file-open
commands, shortcuts, registered capabilities, uninstall entries, retained settings
and recovery data. It also verifies that Windows default-app choices and the
Notepad executable remain unchanged. The script refuses to install on the local
development PC and requires an explicit disposable-runner flag.

These checks use an already administrative CI runner and a private desktop. They
do not validate interactive UAC approval/cancellation, administrator credentials
belonging to a different account, SmartScreen, or selecting defaults in Windows
Settings. Those remain manual acceptance checks.

The tag-triggered release workflow runs the installer checks before publishing
the setup executable, portable ZIP and SHA256SUMS.txt.

QckPad release tags use `v<version>+qckpad`, such as `v0.3.0+qckpad`, to preserve
the original project's inherited tags. The version and asset names remain 0.3.0.
The updater compares the numeric version and ignores SemVer build metadata.
