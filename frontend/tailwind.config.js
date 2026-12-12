/** @type {import('tailwindcss').Config} */
// Tema NEXORA Neon Orange Glass (token persis dari nexora/src/styles.css).
// Warna semantik memakai kanal RGB variabel CSS agar varian terang tetap
// terbaca (aksen/status digelapkan di light) sementara dark memakai token
// neon asli: primary #FF7900, success #36D399, warning #FFBD4A,
// danger #FF5C70, info #55A8FF.
const themed = (name) => `rgb(var(--wf-${name}-rgb) / <alpha-value>)`;

export default {
  darkMode: 'class',
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    extend: {
      colors: {
        primary: themed('primary'),
        accent2: '#FF951E',
        accent3: '#FFB347',
        onaccent: '#160B00',
        onstatus: 'var(--wf-on-status)',
        appbg: '#F4F6FB',
        surface: '#FFFFFF',
        ink: '#172033',
        success: themed('success'),
        warning: themed('warning'),
        danger: themed('danger'),
        info: themed('info'),
        darkbg: '#080B12',
        darksurface: '#121927',
        darkink: '#F5F7FA',
        // Skala slate dipetakan ke abu-biru NEXORA agar seluruh kelas slate
        // yang sudah dipakai (teks muted/faint, border, permukaan) konsisten:
        // 400 = muted dark #AAB4C5, 500 = faint, 600 = muted light #526078.
        slate: {
          50: '#F4F6FB',
          100: '#EAF0F8',
          200: '#D9E1EE',
          300: '#C3CDDD',
          400: '#AAB4C5',
          500: '#738096',
          600: '#526078',
          700: '#2A3448',
          800: '#1C2536',
          900: '#121927',
          950: '#080B12',
        },
      },
      fontFamily: {
        sans: ['Inter', 'Manrope', 'system-ui', '-apple-system', "'Segoe UI'", 'Roboto', 'sans-serif'],
      },
      boxShadow: {
        glow: '0 10px 28px rgba(255, 121, 0, 0.22)',
      },
    },
  },
  plugins: [],
};
