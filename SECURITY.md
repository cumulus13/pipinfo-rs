# Security

Report vulnerabilities privately to <cumulus13@gmail.com> or through GitHub
private vulnerability reporting. Please do not open a public issue first.

## Scope notes

- SHA-256 verification detects corruption and mismatch with PyPI's metadata. It
  does not prove a package is trustworthy.
- The web interface listens on loopback and checks the `Host` header, but has no
  authentication; other local users of the same machine can reach it while it runs.
- A Redis or cache directory writable by others can alter cached metadata,
  including download URLs and digests. Use `--no-cache` for sensitive downloads.

## 👤 Author
        
[Hadi Cahyadi](mailto:cumulus13@gmail.com)
    

[![Buy Me a Coffee](https://www.buymeacoffee.com/assets/img/custom_images/orange_img.png)](https://www.buymeacoffee.com/cumulus13)

[![Donate via Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cumulus13)
 
[Support me on Patreon](https://www.patreon.com/cumulus13)