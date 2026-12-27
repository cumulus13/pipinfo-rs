# Architecture

```text
main.rs
 └─ commands.rs ── cli.rs
     ├─ config.rs
     ├─ pypi.rs ──── http.rs (reqwest) · cache.rs (redis)
     │               json.rs · sha256.rs
     ├─ requirements.rs
     ├─ ui/  (mod: spans, wrapping, output · widgets · markdown)
     └─ gui.rs + assets/gui.html
```

## Decisions

| Decision | Reason | Trade-off |
|---|---|---|
| `reqwest` + rustls | Native HTTPS, system certificate verification, no external tools | Building needs a C compiler |
| `clap`, `serde` | Well-tested parsing instead of custom code | Longer compile time |
| Threads, no async | Work is bounded I/O with at most 32 workers | |
| Simple API search | Official and machine readable | Names only; large first download |
| Local web GUI | Cross-platform without a GUI toolkit | Needs a browser |

## Invariants

1. Text reaches the terminal through `ui::Span::new` or `ui::sanitize`.
   Raw output is limited to `--json` (JSON documents).
2. Package names are validated before they appear in a URL.
3. A downloaded file gets its final name only after its digest matches.
4. `--check` bypasses the cache.
5. The web page inserts metadata with `textContent`, never `innerHTML`.

HTTPS is enforced, including on redirects, unless the base URL is `http://`.
A single download is limited to one hour.

Some emoji sequences may misalign a border in certain terminals.

## 👤 Author
        
[Hadi Cahyadi](mailto:cumulus13@gmail.com)
    

[![Buy Me a Coffee](https://www.buymeacoffee.com/assets/img/custom_images/orange_img.png)](https://www.buymeacoffee.com/cumulus13)

[![Donate via Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cumulus13)
 
[Support me on Patreon](https://www.patreon.com/cumulus13)