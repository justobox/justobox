# Vendored Alpine CSP bundle

- Component: `@alpinejs/csp` 3.15.8, unmodified `dist/cdn.min.js` as `alpine.js`.
- Source: https://registry.npmjs.org/@alpinejs/csp/-/csp-3.15.8.tgz
- Archive integrity: `sha512-rQAHFPpxyaicATEjSLeg2Ofedwy82Ft7qK3kRmg+vffe9dOHatR45oCBJ7VZ6Q+WzpEwVvPvx8QLJfchfPxmeA==`.
- Asset SHA-256: `87df87078f7b3a880e91eef7fb0866f5086de52f9289bc96503608311810a7fc`.
- Upstream release: https://github.com/alpinejs/alpine/tree/4674e391f8a7ffa3f0a061d7236f4b550ca98eee
- Selected terms: MIT; retain `LICENSE-alpine.md` and upstream copyright.

The release's `package-lock.json` resolves its bundled `@vue/reactivity` and
`@vue/shared` to 3.1.5. Both npm archives' MIT license files were reviewed and
are retained here. The unminified CSP bundle identifies both bundled modules.
No additional runtime JavaScript package is fetched or installed by the inbox.

Vue sources: https://registry.npmjs.org/@vue/reactivity/-/reactivity-3.1.5.tgz
and https://registry.npmjs.org/@vue/shared/-/shared-3.1.5.tgz.
Selected terms: MIT, preserving Evan You's copyright and permission notices.
The published web folder retains this directory under `vendor/`, deployed at
`/usr/share/justobox/web` in the Docker image and `web/` beside the binary in
the release archive.
Review source, dependencies, exact notices and checksums again on upgrade.
