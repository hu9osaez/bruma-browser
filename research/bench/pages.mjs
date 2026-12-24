// Ten real front-end apps from WebKit/Speedometer. Tab n gets its own site (sNN.localhost).
const P = ['newssite/news-next/dist/index.html', 'newssite/news-nuxt/dist/index.html', 'charts/dist/chartjs.html', 'charts/dist/observable-plot.html',
  'editors/dist/codemirror.html', 'editors/dist/tiptap.html', 'react-stockcharts/build/index.html?type=svg',
  'todomvc/architecture-examples/react-complex/dist/index.html', 'todomvc/architecture-examples/angular-complex/dist/index.html', 'todomvc/architecture-examples/vue-complex/dist/index.html'];
export const url = (n, port = 8765) => `http://s${String(n).padStart(2, '0')}.localhost:${port}/suites/${P[n % P.length]}`;
