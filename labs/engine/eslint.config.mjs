// The lab checks run ESLint from chaos-lab; this config covers the page of
// the Tour lab.
export default [
  {
    files: ["tour/web/*.js"],
    languageOptions: {
      ecmaVersion: "latest",
      sourceType: "module",
      globals: Object.fromEntries(
        ["document", "window", "fetch", "console"].map((name) => [
          name,
          "readonly",
        ]),
      ),
    },
    rules: {
      "no-undef": "error",
      "no-unused-vars": "error",
      "no-eval": "error",
    },
  },
];
