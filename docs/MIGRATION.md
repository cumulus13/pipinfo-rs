# Migrating from the Python version

Options, settings, cache directory and section layout are kept.

## Changed

| Area | Python | Rust |
|---|---|---|
| GUI (`-g`) | PyQt5 window | Local web page with the same tabs; no always-on-top or WebEngine HTML view |
| Search | Scraped `pypi.org/search` | Simple API name index |
| Single search result | Selected automatically | Listed; you confirm |
| Wheel choice | First wheel | Compatible wheel, else sdist |
| `-c` | Needs a forked `rich`; sequential; no `-r` | Built in; parallel; follows `-r` |
| Cache files | `pickle` | JSON (old files are ignored) |
| Lookup of a missing package | Exit 0 | Exit 1 |
| `-a`, `-H`, `-t`, `-u` with several packages | Also printed the overview for earlier ones | Only the requested sections |
| Release date | First file | Earliest upload |
| Configuration | `envdot`, script-adjacent `.env` | Flat files; no script-adjacent `.env` |
| `-V` | Read from `__version__.py` | Built into the binary |

## 👤 Author
        
[Hadi Cahyadi](mailto:cumulus13@gmail.com)
    

[![Buy Me a Coffee](https://www.buymeacoffee.com/assets/img/custom_images/orange_img.png)](https://www.buymeacoffee.com/cumulus13)

[![Donate via Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cumulus13)
 
[Support me on Patreon](https://www.patreon.com/cumulus13)