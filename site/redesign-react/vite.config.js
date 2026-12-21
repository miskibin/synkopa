import {defineConfig} from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import {fileURLToPath,URL} from 'node:url'
export default defineConfig({base:'./',build:{rolldownOptions:{input:['index.html','features.html']}},plugins:[react(),tailwindcss()],resolve:{alias:{'@':fileURLToPath(new URL('./src',import.meta.url))}}})
