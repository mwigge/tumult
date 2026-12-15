// The lab checks run ESLint from chaos-lab; this config covers the page of
// the performance lab.
export default [
  {
    files: ["perflab/web/*.js"],
    languageOptions: {
      ecmaVersion: "latest",
      sourceType: "module",
      globals: Object.fromEntries(
        ["document", "window", "fetch", "setInterval", "console"].map(
          (name) => [name, "readonly"],
        ),
      ),
    },
    rules: {
      "no-undef": "error",
      "no-unused-vars": "error",
      "no-eval": "error",
    },
  },
];
