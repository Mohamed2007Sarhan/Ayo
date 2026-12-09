/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  darkMode: "class",
  theme: {
    extend: {
      colors: {
        accent: "rgb(var(--accent) / <alpha-value>)",
        ink: { 950: "#07090c", 900: "#0b0e13", 800: "#11151c", 700: "#181d26", 600: "#222833", 500: "#2f3745" },
      },
      fontFamily: { sans: ["Inter", "Cantarell", "Ubuntu", "system-ui", "sans-serif"], mono: ["JetBrains Mono", "Ubuntu Mono", "monospace"] },
      boxShadow: { soft: "0 8px 30px rgba(0,0,0,0.35)" },
    },
  },
  plugins: [],
};
