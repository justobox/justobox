# Foundation licensing review

The user approved an exception on 2026-11-22 for independently distributed build tools and operating-system packages using GPL-family terms. Justobox's own code and Rust crate dependencies remain outside that exception. System ABI libraries such as glibc and the GCC runtime remain part of the unmodified OS distribution. No license for Justobox itself has been selected; do not infer a license grant from dependency licenses. Select the project's license before external distribution.

## Rust dependencies

[Cargo.lock](../Cargo.lock) fixes crate versions and archive checksums for the complete resolved graph, including build, test, and non-Linux target dependencies. The generated `target/third-party/crates.csv` inventory records 205 crates, source/repository, release revision where available, declared expression, selected terms, obligations, notice provenance, and the number of Rust files mentioning `unsafe`.

Except for TLS dependencies below and the browser increment's BSD-only `subtle`, each retained expression permits an MIT selection. `encoding_rs` additionally requires BSD-3-Clause for WHATWG-derived tables; select **MIT AND BSD-3-Clause**. The three `(MIT OR Apache-2.0) AND Unicode-3.0` expressions require **MIT AND Unicode-3.0**; both notices are retained. Legacy `MIT/Apache-2.0` declarations were checked against their separate license files and interpreted as alternatives. The two `r-efi` versions permit MIT independently of LGPL; only MIT is selected. Upstream license alternatives are preserved as evidence, without adopting them.

`wasite` 0.1.0 omits the license from its archive; its MIT grant is obtained from the exact release commit `0c72934ad329ab4670eb017581640c2d6eceb289` and preserved. The `wasite` 1.0.2 archive likewise omits the grant. It declares `Apache-2.0 OR BSL-1.0 OR MIT` and the audit selects MIT and preserves the [grant from its published source revision](https://github.com/ardaku/wasite/blob/3f7d6ad926848cd52c8d2142fdb2f43ab01ae8ec/LICENSE_MIT.txt). The newer `whoami` graph includes Apple SDK-derived `objc2` bindings whose own license document questions redistribution permission. It was excluded by locking `tokio-postgres` to 0.7.15, which resolves `whoami` 1.6.1. The audit temporarily records review as pending for only `objc2-core-foundation` and `objc2-system-configuration` 0.3.2 with the exact declared expression `Zlib OR Apache-2.0 OR MIT`. It preserves their available notices and records the unresolved status in the inventory. Recheck upstream terms before distributing these bindings or extending the exception to another revision.

Notices are generated under `target/third-party/crates` and are not committed. The Docker build generates them from the locked dependency sources and copies them into the app image at `/usr/share/justobox/third-party/crates`. MIT requires preserving its copyright and permission notice; Unicode and BSD require their notices too, including the BSD conditions/disclaimer and prohibition on endorsement. The browser increment's copied web assets are recorded below. There are no forks, installers, or additional Python packages in this implementation.

The JMAP metadata increment adds the following exact crates; their archive license files and release provenance were checked against the declarations. MIT is selected independently in each case. Preserve the copyright and permission notices; the existing build gate copies all accompanying license files into the image. No existing crate versions changed.

| Component | Source / release revision | Declared / selected terms |
| --- | --- | --- |
| serde_json 1.0.154 | [serde-rs/json](https://github.com/serde-rs/json/tree/20572a6d066958542d79cdd6cf1a7cd9f0c8e1f8) | MIT OR Apache-2.0 / MIT |
| itoa 1.0.19 | [dtolnay/itoa](https://github.com/dtolnay/itoa/tree/9339ca99a43c550b5ee36e2afe524d1c90413461) | MIT OR Apache-2.0 / MIT |
| zmij 1.0.23 | [dtolnay/zmij](https://github.com/dtolnay/zmij/tree/7b7cc48b58028e8af7be87e94c0c1c8936f1a57c) | MIT / MIT |

The first-run setup uses the already locked Serde 1.0.229 directly for typed request and response schemas. The [published source revision](https://github.com/serde-rs/serde/tree/7fc3b4c30c94f73a96ebd1553f2b090d928fc3a8) declares MIT OR Apache-2.0. MIT is selected and its copyright and permission notice is preserved by the existing image notice generation.

The MIME increment adds the exact crates below without updating existing locked versions. Archive license files, release revisions, nested notices, and attribution were checked against declarations. MIT is selected independently except for `encoding_rs`'s required BSD combination. The notice generator now preserves nested `LICENSES/` and README attribution, including the Stalwart Labs copyright that accompanies the parser and hashing library's MIT grants. These notices are copied into the image by the existing Docker build gate.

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

The parser's 1.x series requires a newer Rust toolchain than this repository's pinned builder. Version 0.11.9 retains the 0.11-series corruption/panic fixes; input, structure, and output bounds wrap its best-effort parser. No optional serialization or web asset dependencies are enabled.

Regenerate and review with `python3 scripts/review_dependencies.py` (requires Cargo). This gate recognizes only expressions already reviewed and verifies notice evidence. It supports review; it does not replace checking changed license texts, nested notices, provenance, and the exact new revision. Remove stale notice directories under the ignored build directory when dependencies leave the graph, after verifying the targets.

Inline inbound spam checks use the already locked [bytes 1.12.2](https://crates.io/crates/bytes/1.12.2) and [reqwest 0.12.28](https://crates.io/crates/reqwest/0.12.28) as direct dependencies. Their packaged license files confirm MIT for bytes and MIT OR Apache-2.0 for reqwest. Select MIT and retain both crates' MIT notices. This change adds no crate versions or scanner binaries to the distribution.

## Deployment and toolchain components

| Component | Exact source | Terms / obligations |
| --- | --- | --- |
| PostgreSQL 18.3 / Debian database image | `docker.io/library/postgres@sha256:78481659c47e862334611ccdaf7c369c986b3046da9857112f3b309114a65fb4` | PostgreSQL license and bundled component terms; OS packages under the approved exception. Retain image copyright files and applicable source obligations. |
| Debian bookworm slim / Rust runtime and web builder base | `docker.io/library/debian@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e` | Debian OS package terms under the approved exception. Keep installed copyright files and meet corresponding source obligations. |
| Rust 1.93.1 / Debian builder | `docker.io/library/rust@sha256:c38b1b917cb749e50aea7dd6e87f6e315d62a4bc84e38d63f5eb8b1908db1b9a` | Rust/Cargo MIT or Apache-2.0 (MIT selected), LLVM and bundled toolchain notices; OS/build tools under the exception. Builder is not copied to the runtime. |
| Clippy 1.93.1 | Rustup component for the builder's pinned 1.93.1 toolchain | MIT or Apache-2.0; MIT selected. Build-only; toolchain licensing notices apply. |
| Node.js 18.19 and npm (Debian bookworm) in the image build stage | Debian 12 packages, installed only in the `web-build` stage and inherited by `http-check` | Node.js terms (permissive, ISC-style and bundled component notices); npm Artistic License 2.0 plus bundled notices. Build-time only: neither Node.js, npm, nor the installed `tests/ui` npm packages (TypeScript, Playwright, types) are copied into the runtime image or the release archive. |
| Host Node.js 18+ with the pinned `tests/ui` npm toolchain | Independently installed Node.js; `tests/ui/package-lock.json` pins typescript 5.9.3, @types/node 24.19.4, playwright 1.58.2 | Node.js permissive terms; TypeScript Apache-2.0; @types/node and Playwright Apache-2.0. Used for type checking, the web asset export, and browser tests only; none of it ships in deployed artifacts. |
| Host Python 3.14.2 and Ruff 0.14.10 used for verification | Independently installed tools | Python PSF-2.0 plus bundled notices; Ruff MIT. No new Python packages are installed or redistributed. Python 3.11+ and a compatible Ruff are supported host tools. |

The measured image platform is Linux amd64. Package inventories cover 145 PostgreSQL-image and 413 Rust-image Debian packages, including exact binary/source package versions, SHA-256 hashes of their installed copyright files, and declared license labels. These labels retain Debian's spelling; they are not rewritten as guessed SPDX expressions. Full authoritative terms and component-specific AND/OR combinations remain at `/usr/share/doc/<package>/copyright` in the pinned images; `/usr/share/common-licenses` and toolchain notices are retained unchanged. Regenerate with `python3 scripts/review_images.py`. PostgreSQL, Rust, and Debian slim inventories are written to `target/third-party/images/`; these generated files are not committed.

PostgreSQL's copyright file includes PostgreSQL, regex/Tcl, BSD, Unicode and contrib-specific terms; reviewing the server's headline license alone is insufficient. The image inventories include GPL/LGPL packages (for example Bash, coreutils, glibc, and build tools), accepted solely under the approved OS/tools exception. Required combined terms apply; alternatives do not authorize removing notices.

These are local development images, not a published release. Before distributing images, preserve all notices, supply corresponding source or valid offers where required by the exact component terms, and record the release's source delivery mechanism. An upstream registry link alone is not a substitute for those obligations. Review all changed image/toolchain packages and provenance before updating digests.

## Browser authentication and test tooling additions

The browser increment adds 20 locked Rust crates, without upgrading existing versions. Exact crates.io archives (checksums in `Cargo.lock`), release revision metadata, license files and nested notices were reviewed. The generated inventory now contains 123 crates. MIT is independently selected for the additions below except `subtle`, which requires BSD-3-Clause. Retain all copyright and permission notices; for BSD retain the conditions/disclaimer and do not imply endorsement. The existing image notice gate preserves these files. SHA-1 is used only by the WebSocket protocol handshake, never for passwords or session credentials.

| Component/version | Release revision | Selected terms |
| --- | --- | --- |
| argon2 0.5.3 | 5b6a74e0799955b21c9d3854de1674a78a472648 | MIT |
| base64ct 1.8.3 | 9adf88fe3e6e0fb9f8cf20b54747aff67a3eca6e | MIT |
| blake2 0.10.6 | 1f727ce37ff40fa0cce84eb8543a45bdd3ca4a4e | MIT |
| block-buffer 0.10.4 | 6d35952d3d3b124bc1049ad6fb406b42b1ce4bfe | MIT |
| cpufeatures 0.2.17 | 9d92d5e95ab4c07c5d8bfd024bf2a17e96d20feb | MIT |
| crypto-common 0.1.7 | 66a997ccf5776ce873da5a48e2885a9908e940f6 | MIT |
| data-encoding 2.11.1 | 834737d9c3dc957ce1b653959e3f35061dd77ade | MIT |
| digest 0.10.7 | 344389411fd9718a0742435152e933a9e71461ee | MIT |
| generic-array 0.14.7 | 1397d2bb40c406901b7827161b73b34b056cbe3a | MIT |
| http 1.5.0 | e559023f67e3fad6ecc3ee91307be178e0f13626 | MIT |
| httparse 1.10.1 | 9f29e79f9832dbd0ae5220acb17c1866745bdecd | MIT |
| password-hash 0.5.0 | d80228437165f30bb20a2136d39e4c2de9cae5a5 | MIT |
| rand_core 0.6.4 | 89a1336b934c68ddce548127c6f8afd910b35a18 | MIT |
| sha1 0.10.7 | 0b32162344ab2bbc3749889370927ae49137d4ae | MIT |
| subtle 2.6.1 | 5457b5448b021d1da101ababbb854e6657233943 | BSD-3-Clause |
| thiserror 2.0.21 | b1827ee06f81a7d7f954e676771e19a97f9f8e3b | MIT |
| thiserror-impl 2.0.21 | b1827ee06f81a7d7f954e676771e19a97f9f8e3b | MIT |
| tungstenite 0.28.0 | 2d4abe8dba23b283c1a3d2f4f4937c2f9a8d91e7 | MIT |
| utf-8 0.7.6 | 9b4165786edaea2ef9cf48f75756537eacf7f20d | MIT |
| version_check 0.9.5 | d77ef9f27cc336719b2d839d09ee6635dd22f758 | MIT |

The pinned browser runtime asset and bundled Vue modules select MIT; see the [asset provenance and retained notices](../crates/server/web/vendor/README.md). These files are copied into the runtime image, unlike the host-only test tools.

The user explicitly requested Playwright for UI acceptance. `tests/ui/package-lock.json` pins Playwright and playwright-core 1.58.2 to npm integrity hashes; select Apache-2.0 and preserve their `LICENSE`, `NOTICE` (Microsoft/Puppeteer provenance), and playwright-core `ThirdPartyNotices.txt` when redistributing the test tools. The latter lists 133 bundled components and their exact versions/terms; its MIT, Apache, ISC and BSD notices were inspected for copyleft or ambiguous grants. Install with `--ignore-scripts --omit=optional`: optional Darwin `fsevents` 2.3.2 is excluded, rather than running its native install script. If included later, review its exact archive and bundled native notices before using it.

The TypeScript migration adds two host-only dev dependencies (and one transitive type-declaration dependency) to the same lockfile:

| Component / npm revision | Selected terms / obligations |
| --- | --- |
| typescript 5.9.3 | Apache-2.0, with bundled First/Third-party notices; MIT-attributed components retained. Build/type-check tool only, not shipped in any image or release archive. TypeScript 7.0.2 was inspected and set aside: it distributes platform compiler binaries through optional packages that the pinned `--omit=optional` install excludes. |
| @types/node 24.19.4 | MIT; preserve the DefinitelyTyped copyright and permission notice. Type declarations only; no runtime code is shipped. |
| undici-types 7.24.6 | MIT; transitive type-declaration dependency of @types/node covering Node's undici. Host-only, no runtime code is shipped. |

Playwright downloads independently distributed test browsers/tools, outside the application image: Chromium/Chrome for Testing 145.0.7632.6 (revision 1208), FFmpeg revision 1011 and Windows winldd revision 1007 in the recorded Windows run. Chromium's `LICENSE.headless_shell` and FFmpeg's `COPYING.LGPLv2.1` remain in the Playwright tool cache. Winldd's [source notices](https://github.com/microsoft/playwright/blob/ce480a952553175eae75342aad2c5e86cdf2cbba/browser_patches/winldd/PrintDeps.cpp) require MIT **and** Apache-2.0 attribution (Julien Waechter and Microsoft); its [build marker](https://github.com/microsoft/playwright/blob/ce480a952553175eae75342aad2c5e86cdf2cbba/browser_patches/winldd/BUILD_NUMBER) is 1007. Retain both source notices and the Apache license if redistributing it; the downloaded executable does not itself supply a separate license file. These build/test tools fall within the approved OS/tool exception; neither their binaries nor npm packages are shipped with Justobox. Any redistribution requires a separate inventory of all browser/tool components, retained notices and applicable source obligations; an Apache license on Playwright does not relicense those binaries.

Recorded Windows executable SHA-256 values (these artifacts are not committed):

| Artifact | SHA-256 |
| --- | --- |
| Chromium headless shell 1208 | `ac9bc025ed6be1ba6cf403116a68d2467c3e8da03844e642498e77cc2c799ac2` |
| FFmpeg 1011 | `5b8f3f59ba61685828939ff3c833109748adbdea2fff4b4ae570c9fc0fc1ff4d` |
| Winldd 1007 | `020bac54c953c65a0940b314c8afadd2854de2d83125e7b1393054fafd21f330` |

## TLS submission dependencies

The locked graph adds Rustls 0.23.46, rustls-pemfile 2.2.0 and rustls-pki-types 1.16.0 (MIT selected), rustls-webpki 0.103.17 and untrusted 0.9.0 (ISC), and ring 0.17.14 (Apache-2.0 AND ISC). Ring also retains its nested once_cell MIT/Apache notices and BoringSSL attribution. Exact archive license files and release revisions were inspected; the generated inventory records all 145 crates, including added build and Windows target dependencies. No GPL-family crate terms are selected. Retain ISC copyright/grants and Apache license/attribution/NOTICE, mark modifications when applicable, and preserve all shipped notices. The build gate copies all nested notices into the image and now verifies ISC/Apache grants.

The DKIM increment uses the already locked ring 0.17.14 directly for RSA-SHA256 and SHA-256. Its source, selected Apache-2.0 AND ISC terms and retained notices are unchanged; no crate version or transitive dependency is added. Managed DKIM preparation invokes the independently installed host OpenSSL executable to generate keys. This change adds no OpenSSL package to the application runtime image. The committed RSA fixtures were independently generated for tests and contain no production secrets.

The DNS publication check adds Hickory Resolver 0.26.4 with its Tokio feature, without system configuration or encrypted-DNS features, and directly uses the already locked Tokio 1.54.1. The exact 60 added crates, source revisions, selected non-GPL terms, supplemental license provenance and redistribution obligations are recorded in the [DNS dependency review](dkim-dns-dependencies.md). Existing locked versions remain unchanged. The tested notice gate now preserves omitted JNI workspace grants and requires Unicode-only and combined MIT/Apache notices.

## External ACME client

The supported operator workflow selects [Certbot 5.10.0](https://github.com/certbot/certbot/releases/tag/v5.10.0) with the built-in webroot authenticator. The [tagged license](https://github.com/certbot/certbot/blob/v5.10.0/LICENSE.txt) specifies Apache-2.0. Justobox does not bundle Certbot, its Python dependencies, or a Certbot image. The optional Ansible deployment below installs the distribution-maintained Certbot package. Any redistribution must review the exact distribution and retain applicable license, copyright and NOTICE text and mark modified files.

## Ansible server provisioning

The [optional Ansible workflow](../ansible/README.md) installs independently distributed OS packages/tools under the approved exception. It adds no Justobox crate dependency or copied upstream application code. Its controller requirements are pinned in [requirements.txt](../ansible/requirements.txt). The exact installed wheel license files and metadata were inspected during local verification:

| Component / PyPI revision | Selected terms / obligations |
| --- | --- |
| ansible-core 2.19.4 | GPL-3.0-or-later, solely as an independent automation tool under the exception. Preserve COPYING, supplemental Apache/BSD/MIT/PSF notices, and corresponding-source obligations on redistribution. |
| Jinja2 3.1.6; MarkupSafe 3.0.4 | BSD-3-Clause; preserve copyright, conditions and disclaimer. |
| PyYAML 6.0.4 | MIT; preserve copyright and permission notice. |
| packaging 26.4 | BSD-2-Clause selected independently of Apache-2.0; preserve copyright, conditions and disclaimer. |
| resolvelib 1.2.1 | ISC; preserve copyright and permission notice/disclaimer. |
| cryptography 50.0.2 | BSD-3-Clause selected independently of Apache-2.0; preserve its notices. Binary-wheel bundled components require an additional inventory before redistribution. |
| cffi 2.1.1 | MIT-0 primary grant; retain the complete license file and review bundled libffi/system components before redistribution. |
| pycparser 3.12 | BSD-3-Clause; preserve copyright, conditions and disclaimer. |

These are operator/controller tools from the exact PyPI releases, not shipped with the Justobox executable. Python/venv, pip/setuptools, OpenSSL, systemd, nftables, ACL utilities, CA certificates and distribution PostgreSQL/Certbot packages remain independently distributed OS/tools. Local validation used the already recorded Rust/Debian image,; it did not redistribute those tools or install a selected RustFS release.

The disposable Ansible CI container uses the pinned Debian bookworm slim image above and installs validation tools from the Debian package repositories. The verified amd64 run used ca-certificates `20250419~deb12u2` (GPL-2-or-later and MPL-2.0), netbase `6.4` (GPL-2-only), nftables `1.0.6-2+deb12u2` (GPL-2-only and GPL-2-or-later components), openssl `3.0.22-1~deb12u2` (Apache-2.0 and bundled terms, Artistic selected where offered as a GPL alternative), and python3-venv `3.11.2-1+b1` (Python and Debian packaging terms). The container is discarded after the test and is not published. Debian supplies the full notices in `/usr/share/doc/<package>/copyright` and referenced common licenses. Any redistribution must retain those notices and fulfill applicable source obligations under the OS/tool exception.

Deployment requires operator-supplied immutable RustFS and Justobox executable checksums and exact-release license/build review references. Before selecting a RustFS binary, review its full direct/transitive graph and bundled assets against this repository's non-GPL application policy; a headline project license is not enough. Preserve upstream provenance and attribution with distributed binaries.

The application's S3 client uses `object_store` 0.12.4 from crates.io under Apache-2.0, the grant provided in the archive's `LICENSE.txt`. The locked dependency review records transitive selections and preserves notices in the distribution's third-party directory.


Each provisioned host records exact binary/source package versions, hashes of installed copyright files, and artifact review references under `/var/lib/justobox-deployment`. OS package terms remain authoritative in `/usr/share/doc/<package>/copyright` and `/usr/share/common-licenses`. Review the selected revisions before deployment and preserve these notices, corresponding source/offers where required, and the chosen source-delivery mechanism before redistributing a VM/image. Host inventory supports review; it is not automatic license clearance. Select Justobox's own license before external distribution, as required above.

## RustFS acceptance image

The disposable acceptance fixture pulls RustFS 1.0.7 directly from Docker Hub. The OCI index is `sha256:69bd3c4d8d79b74723bfd68c9fbd9085155d4d4b44a5a136d87502f3075cc68c`. The pin applies to the isolated test. Local and Ansible deployments require their own reviewed artifacts. Justobox distributions do not bundle the image.

- RustFS source revision `03c8a1733d57a6ffc3095f63f765d396f5d04a3a` uses Apache-2.0. Retain its license and applicable attribution and NOTICE material, and mark modified files when distributing changes. The upstream release publishes a CycloneDX dependency inventory and build provenance. The inventory identifies crates and revisions but omits their license terms. The release's source includes its dependency license policy. The release inventory leaves the transitive license and bundled asset review open for deployment or redistribution. [Release and inventory](https://github.com/rustfs/rustfs/releases/tag/1.0.7) · [Source license policy](https://github.com/rustfs/rustfs/blob/1.0.7/deny.toml)
- The image carries the RustFS `rc` CLI 0.1.38. Select MIT for the CLI's own code and retain its copyright and permission notice. The CLI source carries an advisory policy. [CLI release](https://github.com/rustfs/cli/releases/tag/v0.1.38) · [MIT grant](https://github.com/rustfs/cli/blob/v0.1.38/LICENSE-MIT) · [CLI advisory policy](https://github.com/rustfs/cli/blob/v0.1.38/deny.toml)
- The OCI SPDX attestations list matching Alpine package versions and license declarations for amd64 and arm64. Inspect them with `docker buildx imagetools inspect <pinned-image> --format '{{json .SBOM}}'`. The independent OS package exception covers BusyBox and its split packages (1.37.0-r31), Coreutils and its split packages (9.11-r0), Alpine baselayout and data (3.7.2-r1), apk-tools and libapk (3.0.9-r0), scanelf (1.3.9-r1), acl-libs (2.3.2-r1), libattr (2.5.2-r2), libidn2 (2.3.8-r0), libunistring (1.4.2-r0), and musl-utils (1.2.6-r3). Select BSD-3-Clause for zstd-libs 1.6.0-r1. Preserve the applicable package notices and fulfill corresponding-source and relinking requirements where the selected terms require them before redistributing the image. [Image source](https://github.com/rustfs/rustfs/blob/1.0.7/Dockerfile) · [Registry release](https://hub.docker.com/r/rustfs/rustfs/tags?name=1.0.7)

## Ubuntu release tooling

The release workflow uses [actions/checkout v6.0.2](https://github.com/actions/checkout/tree/de0fac2e4500dabe0009e67214ff5f5447ce83dd) under the [MIT license](https://github.com/actions/checkout/blob/de0fac2e4500dabe0009e67214ff5f5447ce83dd/LICENSE). Preserve its copyright and license notice if redistributing the action. The release archive contains the binary and applicable crate and web notices.

## GitHub Actions artifact upload

The dev build uses [actions/upload-artifact v7.0.2 at cf430e0](https://github.com/actions/upload-artifact/tree/cf430e030ddbb5b0abf93d22962f4752f3646cd9) as a CI tool under its [MIT license](https://github.com/actions/upload-artifact/blob/cf430e030ddbb5b0abf93d22962f4752f3646cd9/LICENSE). Its pinned runtime lockfile dependencies declare MIT (including MIT/X11), ISC, Apache-2.0, BSD-3-Clause, 0BSD, and BlueOak-1.0.0. Where the lock resolves a component with Apache-2.0 AND BSD-3-Clause, both sets of obligations apply. The `buffers` 0.1.1 npm package omits license metadata. Its runtime `index.js` matches the [upstream revision declaring MIT/X11](https://github.com/bitpay/node-buffers/commit/1b745ee35d33eb166e15ef1866073a07c6d7de87) byte for byte. GitHub supplies the action and its dependencies on the runner. Justobox artifacts contain neither. If redistributing the action separately, retain upstream copyright, license and notice files for it and its dependencies.

## JavaScript and TypeScript lint tooling

The [lint lockfile](../tools/lint/package-lock.json) records the npm registry source, version, integrity hash and declared license of ESLint 10.17.0 (MIT), @typescript-eslint/parser 8.79.0 (MIT), TypeScript 5.9.3 (Apache-2.0), and their exact transitive dependencies. The resolved graph uses MIT, ISC, BSD-2-Clause, BSD-3-Clause, Apache-2.0 and BlueOak-1.0.0. Preserve applicable copyright, license and notice files on redistribution, including TypeScript's third-party notices and Apache attribution and change notices where applicable. These packages run locally and in CI and are outside the application build and release.

Three npm packages lack standalone license files. The imurmurhash 0.1.4 archive includes the MIT grant in its README. The natural-compare 1.4.0 README at [its release revision](https://github.com/litejs/natural-compare-lite/tree/eec83eee67cfac84d6db30cdd65363f155673770) identifies the copyright holder and references the [author's MIT grant](https://litejs.com/MIT-LICENSE.txt). The @humanfs/types 0.15.0 archive's declaration source matches [its published source revision](https://github.com/humanwhocodes/humanfs/tree/85069f193cbacc371c3beb649ce746f8c5a493be/packages/types), whose package metadata declares Apache-2.0. The [core package at that revision](https://github.com/humanwhocodes/humanfs/blob/85069f193cbacc371c3beb649ce746f8c5a493be/packages/core/LICENSE) supplies the Apache-2.0 license text. Preserve these upstream notices if redistributing the tools.

CI installs [Node.js 24.12.0](https://github.com/nodejs/node/blob/v24.12.0/LICENSE) through [actions/setup-node v6.4.0](https://github.com/actions/setup-node/tree/48b55a011bda9f5d6aeb4c2d9c7362e8dae4041e). Keep the Node distribution's bundled license inventory if redistributing it. The action is MIT, and its pinned dependency notices record MIT, ISC, 0BSD, Apache-2.0, and Apache-2.0 AND BSD-3-Clause. Preserve the action and bundled dependency notices on redistribution, including both terms of the combined expression.

## GitHub Actions build cache

The Ubuntu build uses [actions/cache v5.1.0](https://github.com/actions/cache/tree/caa296126883cff596d87d8935842f9db880ef25) as a CI tool under its [MIT license](https://github.com/actions/cache/blob/caa296126883cff596d87d8935842f9db880ef25/LICENSE). The bundled runtime dependencies in the pinned lockfile declare MIT, ISC, 0BSD, Apache-2.0, and Apache-2.0 AND BSD-3-Clause. Both sets of obligations apply to the combined expression. The release archive excludes the action and its dependencies. If redistributing the action separately, preserve the applicable copyright, license, and notice files.
