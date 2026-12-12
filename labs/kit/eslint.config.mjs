// The lab checks run ESLint from chaos-lab; this config covers the kit shell
// and the home page of the labs shell.
export default [
  {
    files: ["labkit/web/*.js"],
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
