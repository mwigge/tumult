// The lab checks run ESLint from chaos-lab; this config covers the page of
// the DR lab.
export default [
  {
    files: ["drlab/web/*.js"],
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
