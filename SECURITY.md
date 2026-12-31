# Security

If you find a way Magpie could harm somebody, please don't open a public issue. Use **Security > Report a vulnerability** on this project's GitHub page, which only the maintainer can read.

What Magpie does for your safety, and where it ends:

- The history is encrypted on disk with AES-256-GCM. The key lies in your login keychain. That protects it from other users of the Mac and from somebody who only has the disk. It does **not** protect it from a program that runs as you.
- Copies that a password manager marks as private are never kept, and neither is anything copied while one of the apps on the skip list is in front.
- Magpie sends nothing anywhere. One setting goes online, and it is off until you turn it on: asking websites for the names of links you copied.
- The permission to hear keys is a strong one. Build from source, or only run a copy from somebody you trust.
