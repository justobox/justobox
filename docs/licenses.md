# Foundation licensing review

The user approved an exception on 2026-11-22 for independently distributed build
tools and operating-system packages using GPL-family terms. Julim's own code and
Rust crate dependencies remain outside that exception. System ABI libraries such
as glibc and the GCC runtime remain part of the unmodified OS distribution.
No license for Julim itself has been selected; do not infer a license grant from
dependency licenses. Select the project's license before external distribution.

## Rust dependencies

[Cargo.lock](../Cargo.lock) fixes crate versions and archive checksums for the
complete resolved graph, including build, test, and non-Linux target dependencies.
The generated `target/third-party/crates.csv` inventory records 103 crates, source/repository,
release revision where available, declared expression, selected terms, obligations,
notice provenance, and the number of Rust files mentioning `unsafe`.

Each retained expression permits an MIT selection. `encoding_rs` additionally
requires BSD-3-Clause for WHATWG-derived tables; select **MIT AND BSD-3-Clause**.
The three
`(MIT OR Apache-2.0) AND Unicode-3.0` expressions require **MIT AND Unicode-3.0**;
both notices are retained. Legacy `MIT/Apache-2.0` declarations were checked
against their separate license files and interpreted as alternatives. The two
`r-efi` versions permit MIT independently of LGPL; only MIT is selected.
Upstream license alternatives are preserved as evidence, without adopting them.

`wasite` 0.1.0 omits the license from its archive; its MIT grant is obtained from
the exact release commit `0c72934ad329ab4670eb017581640c2d6eceb289` and preserved.
The newer `whoami` graph includes Apple SDK-derived `objc2` bindings whose own
license document questions redistribution permission. It was excluded by locking
`tokio-postgres` to 0.7.15, which resolves `whoami` 1.6.1. Retain this constraint
when reviewing upgrades; do not run an unrestricted lockfile update and assume
the prior license review still applies.

Notices are generated under `target/third-party/crates` and are not committed.
The Docker build generates them from the locked dependency sources and copies
them into the app image at `/usr/share/julim/third-party/crates`.
MIT requires preserving its copyright and permission notice; Unicode and BSD
require their notices too, including the BSD conditions/disclaimer and prohibition
on endorsement. There are no copied web assets,
forks, installers, or additional Python packages in this implementation.

The JMAP metadata increment adds the following exact crates; their archive
license files and release provenance were checked against the declarations.
MIT is selected independently in each case. Preserve the copyright and
permission notices; the existing build gate copies all accompanying license
files into the image. No existing crate versions changed.

| Component | Source / release revision | Declared / selected terms |
| --- | --- | --- |
| serde_json 1.0.154 | [serde-rs/json](https://github.com/serde-rs/json/tree/20572a6d066958542d79cdd6cf1a7cd9f0c8e1f8) | MIT OR Apache-2.0 / MIT |
| itoa 1.0.19 | [dtolnay/itoa](https://github.com/dtolnay/itoa/tree/9339ca99a43c550b5ee36e2afe524d1c90413461) | MIT OR Apache-2.0 / MIT |
| zmij 1.0.23 | [dtolnay/zmij](https://github.com/dtolnay/zmij/tree/7b7cc48b58028e8af7be87e94c0c1c8936f1a57c) | MIT / MIT |

The MIME increment adds the exact crates below without updating existing locked
versions. Archive license files, release revisions, nested notices, and attribution
were checked against declarations. MIT is selected independently except for
`encoding_rs`'s required BSD combination. The notice generator now preserves
nested `LICENSES/` and README attribution, including the Stalwart Labs copyright
that accompanies the parser and hashing library's MIT grants. These notices are
copied into the image by the existing Docker build gate.

| Component | Release revision | Declared / selected terms |
| --- | --- | --- |
| [mail-parser 0.11.9](https://crates.io/crates/mail-parser/0.11.9) | `918cc0c891f5e2a0009ccab4e935e91f68c673be` | Apache-2.0 OR MIT / MIT |
| [encoding_rs 0.8.44](https://crates.io/crates/encoding_rs/0.8.44) | `8e8556af3cf976392b993a9dbe07456a5ef58469` | (Apache-2.0 OR MIT) AND BSD-3-Clause / MIT AND BSD-3-Clause |
| [hashify 0.2.9](https://crates.io/crates/hashify/0.2.9) | `74bd8a251dff8a514039e035a6437eabf1b9fd57` | Apache-2.0 OR MIT / MIT |
| [indexmap 2.14.2](https://crates.io/crates/indexmap/2.14.2) | `41a870887c4c77adf665886e63df08f406bfe37a` | Apache-2.0 OR MIT / MIT |
| [hashbrown 0.17.2](https://crates.io/crates/hashbrown/0.17.2) | `838464314d0fac9e797c9dc1da99e5a4c07c54ae` | MIT OR Apache-2.0 / MIT |
| [equivalent 1.0.3](https://crates.io/crates/equivalent/1.0.3) | `4ee88130bd4ab3229e785533da2af641be22deac` | Apache-2.0 OR MIT / MIT |
| [core_detect 1.0.0](https://crates.io/crates/core_detect/1.0.0) | `a0f957776563806e7d20978471676e0db72892ba` | MIT/Apache-2.0 / MIT |
| [multiversion_no_op 1.0.0](https://crates.io/crates/multiversion_no_op/1.0.0) | `5463f2d9272305f21eed5111eaf221a195abf2f4` | Apache-2.0 OR MIT / MIT |
| [simdutf8 0.1.5](https://crates.io/crates/simdutf8/0.1.5) | `87ee8d9d20b849eae1974a82b248ee6fe7491bcc` | MIT OR Apache-2.0 / MIT |

The parser's 1.x series requires a newer Rust toolchain than this repository's
pinned builder. Version 0.11.9 retains the 0.11-series corruption/panic fixes;
input, structure, and output bounds wrap its best-effort parser. No optional
serialization or web asset dependencies are enabled.

Regenerate and review with `python3 scripts/review_dependencies.py` (requires Cargo).
This gate recognizes only expressions already reviewed and verifies notice evidence.
It supports review; it does not replace checking changed license texts, nested
notices, provenance, and the exact new revision. Remove stale notice directories
under the ignored build directory when dependencies leave the graph, after verifying the targets.

## Deployment and toolchain components

| Component | Exact source | Terms / obligations |
| --- | --- | --- |
| PostgreSQL 18.3 / Debian runtime | `docker.io/library/postgres@sha256:78481659c47e862334611ccdaf7c369c986b3046da9857112f3b309114a65fb4` | PostgreSQL license and bundled component terms; OS packages under the approved exception. Retain image copyright files and applicable source obligations. |
| Rust 1.93.1 / Debian builder | `docker.io/library/rust@sha256:c38b1b917cb749e50aea7dd6e87f6e315d62a4bc84e38d63f5eb8b1908db1b9a` | Rust/Cargo MIT or Apache-2.0 (MIT selected), LLVM and bundled toolchain notices; OS/build tools under the exception. Builder is not copied to the runtime. |
| Clippy 1.93.1 | Rustup component for the builder's pinned 1.93.1 toolchain | MIT or Apache-2.0; MIT selected. Build-only; toolchain licensing notices apply. |
| Host Python 3.14.2 and Ruff 0.14.10 used for verification | Independently installed tools | Python PSF-2.0 plus bundled notices; Ruff MIT. No new Python packages are installed or redistributed. Python 3.11+ and a compatible Ruff are supported host tools. |

The measured image platform is Linux amd64. Package inventories cover 145
PostgreSQL-image and 413 Rust-image Debian packages, including exact binary/source
package versions, SHA-256 hashes of their installed copyright files, and declared
license labels. These labels retain Debian's spelling; they are not rewritten as
guessed SPDX expressions. Full authoritative terms and component-specific AND/OR
combinations remain at `/usr/share/doc/<package>/copyright` in the pinned images;
`/usr/share/common-licenses` and toolchain notices are retained unchanged.
Regenerate with `python3 scripts/review_images.py`. PostgreSQL and Rust inventories
are written to `target/third-party/images/`; these generated files are not committed.

PostgreSQL's copyright file includes PostgreSQL, regex/Tcl, BSD, Unicode and
contrib-specific terms; reviewing the server's headline license alone is insufficient.
Both image inventories include GPL/LGPL packages (for example Bash, coreutils,
glibc, and build tools), accepted solely under the approved OS/tools exception.
Required combined terms apply; alternatives do not authorize removing notices.

These are local development images, not a published release. Before distributing
images, preserve all notices, supply corresponding source or valid offers where
required by the exact component terms, and record the release's source delivery
mechanism. An upstream registry link alone is not a substitute for those obligations.
Review all changed image/toolchain packages and provenance before updating digests.
