# DKIM DNS dependency review

The DNS verification increment adds the exact crates below; no previously locked
crate versions change. Source archives are fixed by checksums in `Cargo.lock`.
The existing Tokio 1.54.1 dependency is now used directly for the bounded lookup.

Exact archive license files, release metadata and accompanying notices were
checked against declared expressions. Select MIT independently where available,
Unicode-3.0 for ICU components, and MIT AND Apache-2.0 for Moka (its Caffeine-derived
frequency sketch and timer wheel are Apache-only). Preserve copyright, permission
and Unicode notices; for Apache preserve license, attribution/NOTICE and any
modification notices. Do not imply endorsement. The image build copies these
notices through the existing dependency gate.

Three Android-only archives omit their workspace MIT grant. The dependency
gate supplements jni 0.22.4, jni-macros 0.22.4 and jni-sys-macros 0.4.1 from
the exact upstream revision shown below, retaining their original attribution.
The URL provenance is recorded in the generated inventory. No GPL-family crate
terms are selected. All targets, build dependencies and test dependencies are
included in the 205-crate generated inventory, including these unused-on-Linux
Android components. System DNS configuration and encrypted-DNS features are
disabled; no new runtime service, OS package or browser asset is added.

| Component / source | Release revision | Declared terms | Selected terms |
| --- | --- | --- | --- |
| [array-const-fn-init 0.1.1](https://crates.io/crates/array-const-fn-init/0.1.1) | `014f6a12f7ec5725b279fdd9e676f593cf664ad2` | MIT/Apache-2.0 | MIT |
| [autocfg 1.5.1](https://crates.io/crates/autocfg/1.5.1) | `2799b09c24e6632f8e653c5cd8fc303e85a906ba` | Apache-2.0 OR MIT | MIT |
| [combine 4.6.9](https://crates.io/crates/combine/4.6.9) | `a2da738ca628bb2e2ef9881fce8e35cbafc455b2` | MIT | MIT |
| [critical-section 1.2.0](https://crates.io/crates/critical-section/1.2.0) | `ed0f84c5ca3697a2166ed76e656c958cd3915b00` | MIT OR Apache-2.0 | MIT |
| [crossbeam-channel 0.5.17](https://crates.io/crates/crossbeam-channel/0.5.17) | `2920c984290229ab4e0ca0452ef09e48a82063f3` | MIT OR Apache-2.0 | MIT |
| [crossbeam-epoch 0.9.21](https://crates.io/crates/crossbeam-epoch/0.9.21) | `2920c984290229ab4e0ca0452ef09e48a82063f3` | MIT OR Apache-2.0 | MIT |
| [crossbeam-utils 0.8.23](https://crates.io/crates/crossbeam-utils/0.8.23) | `2920c984290229ab4e0ca0452ef09e48a82063f3` | MIT OR Apache-2.0 | MIT |
| [displaydoc 0.2.7](https://crates.io/crates/displaydoc/0.2.7) | `20016487354a96b22a7b97974483ae4f51a1bddc` | MIT OR Apache-2.0 | MIT |
| [either 1.19.0](https://crates.io/crates/either/1.19.0) | `1e4326df5972eb4a0ced66cb3b67fa0c5aca8493` | MIT OR Apache-2.0 | MIT |
| [form_urlencoded 1.2.3](https://crates.io/crates/form_urlencoded/1.2.3) | `ad1c66cbff6e318393d872641e30589ff9687b9c` | MIT OR Apache-2.0 | MIT |
| [futures-io 0.3.34](https://crates.io/crates/futures-io/0.3.34) | `705e6b5c0f06535b1aac1cb1989a172b3d45be8c` | MIT OR Apache-2.0 | MIT |
| [futures-macro 0.3.34](https://crates.io/crates/futures-macro/0.3.34) | `705e6b5c0f06535b1aac1cb1989a172b3d45be8c` | MIT OR Apache-2.0 | MIT |
| [hickory-net 0.26.4](https://crates.io/crates/hickory-net/0.26.4) | `12fd043e6b3a7d56c5a53170ed0e7c6517cb96aa` | MIT OR Apache-2.0 | MIT |
| [hickory-proto 0.26.4](https://crates.io/crates/hickory-proto/0.26.4) | `12fd043e6b3a7d56c5a53170ed0e7c6517cb96aa` | MIT OR Apache-2.0 | MIT |
| [hickory-resolver 0.26.4](https://crates.io/crates/hickory-resolver/0.26.4) | `12fd043e6b3a7d56c5a53170ed0e7c6517cb96aa` | MIT OR Apache-2.0 | MIT |
| [icu_collections 2.4.0](https://crates.io/crates/icu_collections/2.4.0) | `031d9e89f6a3fd26a14491e090729d46094328fd` | Unicode-3.0 | Unicode-3.0 |
| [icu_locale_core 2.4.0](https://crates.io/crates/icu_locale_core/2.4.0) | `031d9e89f6a3fd26a14491e090729d46094328fd` | Unicode-3.0 | Unicode-3.0 |
| [icu_normalizer 2.4.0](https://crates.io/crates/icu_normalizer/2.4.0) | `031d9e89f6a3fd26a14491e090729d46094328fd` | Unicode-3.0 | Unicode-3.0 |
| [icu_normalizer_data 2.4.0](https://crates.io/crates/icu_normalizer_data/2.4.0) | `031d9e89f6a3fd26a14491e090729d46094328fd` | Unicode-3.0 | Unicode-3.0 |
| [icu_properties 2.4.0](https://crates.io/crates/icu_properties/2.4.0) | `031d9e89f6a3fd26a14491e090729d46094328fd` | Unicode-3.0 | Unicode-3.0 |
| [icu_properties_data 2.4.0](https://crates.io/crates/icu_properties_data/2.4.0) | `031d9e89f6a3fd26a14491e090729d46094328fd` | Unicode-3.0 | Unicode-3.0 |
| [icu_provider 2.4.0](https://crates.io/crates/icu_provider/2.4.0) | `031d9e89f6a3fd26a14491e090729d46094328fd` | Unicode-3.0 | Unicode-3.0 |
| [idna 1.1.0](https://crates.io/crates/idna/1.1.0) | `91377f48bf35011d042aa5abef9e7f2a0a625aaa` | MIT OR Apache-2.0 | MIT |
| [idna_adapter 1.2.2](https://crates.io/crates/idna_adapter/1.2.2) | `1d9782f32c9e29218542b4a9411a82b35ec5c8cb` | Apache-2.0 OR MIT | MIT |
| [ipnet 2.12.2](https://crates.io/crates/ipnet/2.12.2) | `13c5c5873c02127679b1e8e64b538e4e36942640` | MIT OR Apache-2.0 | MIT |
| [jni 0.22.4](https://crates.io/crates/jni/0.22.4) | `5ae9458a4ec44c5318f37ddc7569c1d4ae8a69e7` | MIT OR Apache-2.0 | MIT |
| [jni-macros 0.22.4](https://crates.io/crates/jni-macros/0.22.4) | `33045a124105c939d1e2cbdcb5a39e5d868ffa03` | MIT OR Apache-2.0 | MIT |
| [jni-sys 0.4.1](https://crates.io/crates/jni-sys/0.4.1) | `65ea279041232aec345dbd9483b3956c788862aa` | MIT OR Apache-2.0 | MIT |
| [jni-sys-macros 0.4.1](https://crates.io/crates/jni-sys-macros/0.4.1) | `64d77b7a5f119d7b55b4e2c169a4668067ff59e6` | MIT OR Apache-2.0 | MIT |
| [litemap 0.8.3](https://crates.io/crates/litemap/0.8.3) | `a14f2dad852be26bad277ae704abf27a15cbfed1` | Unicode-3.0 | Unicode-3.0 |
| [moka 0.12.16](https://crates.io/crates/moka/0.12.16) | `a616ec19e8d4ed938caf8b2c88090331d778d5da` | (MIT OR Apache-2.0) AND Apache-2.0 | MIT AND Apache-2.0 |
| [num-traits 0.2.19](https://crates.io/crates/num-traits/0.2.19) | `7ec3d41d39b28190ec1d42db38021107b3951f3a` | MIT OR Apache-2.0 | MIT |
| [portable-atomic 1.15.0](https://crates.io/crates/portable-atomic/1.15.0) | `e4595528211f1d53b7f4d93e528ef84b491fc871` | Apache-2.0 OR MIT | MIT |
| [potential_utf 0.1.6](https://crates.io/crates/potential_utf/0.1.6) | `a14f2dad852be26bad277ae704abf27a15cbfed1` | Unicode-3.0 | Unicode-3.0 |
| [prefix-trie 0.10.2](https://crates.io/crates/prefix-trie/0.10.2) | `1f70b4d9467e45e0fb34287a7d87bc0b15b56b9d` | MIT OR Apache-2.0 | MIT |
| [rustc_version 0.4.1](https://crates.io/crates/rustc_version/0.4.1) | `eeca449cca83e24150e46739e797aa82e9142809` | MIT OR Apache-2.0 | MIT |
| [same-file 1.0.6](https://crates.io/crates/same-file/1.0.6) | `5799cd323b8eefd17a089c950dac113f66c89c9e` | Unlicense/MIT | MIT |
| [semver 1.0.28](https://crates.io/crates/semver/1.0.28) | `7625c7aa3f0e8ba21e099d1765bcebcb72aa8816` | MIT OR Apache-2.0 | MIT |
| [simd_cesu8 1.2.0](https://crates.io/crates/simd_cesu8/1.2.0) | `b7977cfbebc962b6fa68969bac9c863ae55a8233` | Apache-2.0 OR MIT | MIT |
| [stable_deref_trait 1.2.1](https://crates.io/crates/stable_deref_trait/1.2.1) | `30002b4228f7cdee309217b6bf6eee099dda0b00` | MIT OR Apache-2.0 | MIT |
| [synstructure 0.14.0](https://crates.io/crates/synstructure/0.14.0) | `30cfafe36e42405e717a8e55da042a2835a698d7` | MIT | MIT |
| [tagptr 0.2.0](https://crates.io/crates/tagptr/0.2.0) | `a7e04904e32277eed00fa812613750a6ae891800` | MIT/Apache-2.0 | MIT |
| [tinystr 0.8.5](https://crates.io/crates/tinystr/0.8.5) | `031d9e89f6a3fd26a14491e090729d46094328fd` | Unicode-3.0 | Unicode-3.0 |
| [tokio-macros 2.7.2](https://crates.io/crates/tokio-macros/2.7.2) | `4308c74a65218e8ebea1a84e09c0ba4b0882f881` | MIT | MIT |
| [tracing 0.1.44](https://crates.io/crates/tracing/0.1.44) | `2d55f6faf9be83e7e4634129fb96813241aac2b8` | MIT | MIT |
| [tracing-core 0.1.36](https://crates.io/crates/tracing-core/0.1.36) | `10a9e838a35e6ded79d66af246be2ee05417136d` | MIT | MIT |
| [url 2.5.9](https://crates.io/crates/url/2.5.9) | `ad1c66cbff6e318393d872641e30589ff9687b9c` | MIT OR Apache-2.0 | MIT |
| [utf8_iter 1.1.0](https://crates.io/crates/utf8_iter/1.1.0) | `17ac91ec5c6e18cf31a38dc1c0a704aebd35bb1f` | Apache-2.0 OR MIT | MIT |
| [utf_types 1.0.0](https://crates.io/crates/utf_types/1.0.0) | `3e8dc643be477f9f0be8cfa21e519b742649fa80` | Apache-2.0 OR MIT | MIT |
| [uuid 1.29.3](https://crates.io/crates/uuid/1.29.3) | `266c044a9cd9845de011251525f45a6bee341774` | Apache-2.0 OR MIT | MIT |
| [walkdir 2.5.1](https://crates.io/crates/walkdir/2.5.1) | `c00aa730c3e58ebe9677052c5f123f80d53fc9ff` | Unlicense/MIT | MIT |
| [winapi-util 0.1.11](https://crates.io/crates/winapi-util/0.1.11) | `803874c57dc1f10ecd42f7c86d9de72f53818432` | Unlicense OR MIT | MIT |
| [writeable 0.6.4](https://crates.io/crates/writeable/0.6.4) | `a14f2dad852be26bad277ae704abf27a15cbfed1` | Unicode-3.0 | Unicode-3.0 |
| [yoke 0.8.4](https://crates.io/crates/yoke/0.8.4) | `031d9e89f6a3fd26a14491e090729d46094328fd` | Unicode-3.0 | Unicode-3.0 |
| [yoke-derive 0.8.4](https://crates.io/crates/yoke-derive/0.8.4) | `a59ab860d4bda548e94dfbf992d87fe1f761bc55` | Unicode-3.0 | Unicode-3.0 |
| [zerofrom 0.1.8](https://crates.io/crates/zerofrom/0.1.8) | `e9575f7e4b5aeddfeeb87ada5d3e715950e8233e` | Unicode-3.0 | Unicode-3.0 |
| [zerofrom-derive 0.1.8](https://crates.io/crates/zerofrom-derive/0.1.8) | `ce235d80cf7cbd028e8bd59920420e1203b205b3` | Unicode-3.0 | Unicode-3.0 |
| [zerotrie 0.2.5](https://crates.io/crates/zerotrie/0.2.5) | `a14f2dad852be26bad277ae704abf27a15cbfed1` | Unicode-3.0 | Unicode-3.0 |
| [zerovec 0.11.9](https://crates.io/crates/zerovec/0.11.9) | `031d9e89f6a3fd26a14491e090729d46094328fd` | Unicode-3.0 | Unicode-3.0 |
| [zerovec-derive 0.11.7](https://crates.io/crates/zerovec-derive/0.11.7) | `031d9e89f6a3fd26a14491e090729d46094328fd` | Unicode-3.0 | Unicode-3.0 |
