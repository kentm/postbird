<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="128" height="128" viewBox="0 0 32 32" shape-rendering="crispEdges">
  <title>Postbird</title>
  <defs>
    <path id="flap" fill-rule="evenodd" d="M3 6h12v11h-2v-1h-1v-1h-1v-1h-1v-1H9v-1H8v-1H7v-1H6v-1H5V8H4V7H3Z"/>
    <path id="fold" fill-rule="evenodd" d="M2 8h1v1h1v1h1v1h1v1h1v1h1v1h1v1h1v1H9v1H8v1H7v1H6v1H5v1H4v1H3v1H2Z M3 25v-1h1v-1h1v-1h1v-1h1v-1h1v-1h1v-1h2v1h2v1h2v5Z"/>
    <path id="bird" fill-rule="evenodd" d="M16 25v-2h2v-2h2v-2h1v-2h3v-4h-2v-2h1V9h1V8h4v1h1v1h2v1h-3v2h-1v5h-1v2h-1v1h-2v1h-2v2h-2v1Z"/>
    <path id="wing" fill-rule="evenodd" d="M16 6h1v2h2v2h2v1h1v1h1v1h1v3h-1v1h-4v-1h-1v-1h-1v-2h-1Z"/>
  </defs>
  <g fill="{{ icon_shadow }}" transform="translate(0 1)">
    <use xlink:href="#flap"/>
    <use xlink:href="#fold"/>
    <use xlink:href="#bird"/>
    <use xlink:href="#wing"/>
  </g>
  <use xlink:href="#flap" fill="{{ mix icon_paper foreground 48% }}"/>
  <use xlink:href="#fold" fill="{{ icon_main }}"/>
  <use xlink:href="#bird" fill="{{ icon_main }}"/>
  <use xlink:href="#wing" fill="{{ icon_main_end }}"/>
</svg>
