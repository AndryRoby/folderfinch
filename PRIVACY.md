# Privacy

FolderFinch has no telemetry, no analytics, no crash reports and no accounts. It collects and sends nothing about you, your files or how
you use it.

**It never connects to the internet by itself.** The original program looks for updates and for a list of add-ons; in this fork both
are taken out. What can still connect, and only after you do it yourself:

| Connection | When |
| --- | --- |
| GitHub, for the original program's list of add-ons and themes | you open Settings, Add-ons |
| An FTP or SFTP server | you type or open its address |
| A Git server | you choose fetch, pull, push or clone |
| Your browser | you click a link |
| Other devices on your network (Ferry), cloud accounts (hyperdrive), weather in the Dock | you turn that part on in Settings; all are off |

**Your own network.** Mapped drives, pinned network folders and recent files on a network drive are asked through Windows, as File
Explorer does it, also when the program starts. Computers on your network are looked for when you open Network in the sidebar.

**Commands of other programs in the right-click menu** are loaded from those programs. What they do is up to them.

**On your PC.** Everything the program keeps is in `%LOCALAPPDATA%\Programs\FolderFinch\data` and is deleted when you uninstall it. The
menu counts which of its items you use, by kind of file; names of files are not written there. The log with errors stays on your PC.

Based on the [privacy policy of rustyfiles](https://github.com/gelenmedya/rustyfiles/blob/main/PRIVACY.md).
Questions: support@arling.sk
