# Third-party notices

`rust/ring-core/src/upstream.rs` is adapted from `crates/oura-core` of [open_health](https://github.com/Th0rgal/open_health) (rev 8f616ec). The Rust core also depends, by pinned git revision, on the `oura-protocol`, `oura-link`, `oura-analysis` and `oura-store` crates of [open_oura](https://github.com/Th0rgal/open_oura) (rev 4f7957d) and on `oura-summary` and the patched `oura-store` of open_health. Both projects are distributed under this license:

```
MIT License

Copyright (c) 2026 Thomas Marchand

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

The bluetooth transport (`app/.../ble/RingLink.kt`) follows the design of open_health's iOS `BLETransport.swift`.

No proprietary Oura models, firmware, keys or assets are included in this repository.
