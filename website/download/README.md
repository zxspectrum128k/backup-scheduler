# Where to put the builds

The site (`website\index.html`) links to the files in this directory:

- `BackupScheduler-<version>-setup.exe` — the installer from `dist\` (built by
  `installer\build.ps1`);
- `BackupScheduler-<version>-portable-x64.zip` — the portable archive
  (`installer\build.ps1 -Zip`).

Binaries do not go into git (see `.gitignore`): they are published at release
time. For local testing it is enough to copy the built files here and open
`index.html` — the “Download” button starts working.

