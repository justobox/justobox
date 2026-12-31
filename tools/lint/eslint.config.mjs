import tsParser from "@typescript-eslint/parser";

export default [
    {
        ignores: [
            "**/node_modules/",
            "**/target/",
            "crates/server/web/vendor/",
            "scripts/export-web.mjs",
            "tests/ui/http.mjs",
            "tests/ui/inbox.mjs",
        ],
    },
    {
        files: ["**/*.{js,cjs,mjs,ts,cts,mts}"],
        linterOptions: { noInlineConfig: true },
        rules: {
            "no-constant-binary-expression": "error",
            "no-debugger": "error",
            "no-duplicate-case": "error",
            "no-sparse-arrays": "error",
            "no-unreachable": "error",
            "no-unsafe-finally": "error",
        },
    },
    {
        files: ["**/*.{ts,cts,mts}"],
        languageOptions: { parser: tsParser },
    },
];
