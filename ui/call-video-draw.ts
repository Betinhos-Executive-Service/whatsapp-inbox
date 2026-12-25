// Desenho de um quadro I420 no canvas: WebGL (o shader converte as cores) ou, sem ele, canvas 2D.
import { sourceCoord, toRgba, uprightSize, type VideoFrame420 } from "./call-video-state.ts";

export type Painter = (frame: VideoFrame420) => void;

const VERTEX = "attribute vec2 p,t;varying vec2 v;void main(){v=t;gl_Position=vec4(p,0.,1.);}";
const FRAGMENT =
  "precision mediump float;varying vec2 v;uniform sampler2D Y,U,V;void main(){float y=1.164*(texture2D(Y,v).r-.0627);float u=texture2D(U,v).r-.502,w=texture2D(V,v).r-.502;gl_FragColor=vec4(y+1.596*w,y-.392*u-.813*w,y+2.017*u,1.);}";
/** Cantos da imagem em pé (s, t), na ordem do TRIANGLE_STRIP. */
const CORNERS = [[0, 0], [1, 0], [0, 1], [1, 1]] as const;

/** O canvas fica do tamanho da imagem em pé; o CSS é que a encaixa no painel. */
function fit(canvas: HTMLCanvasElement, frame: VideoFrame420) {
  const size = uprightSize(frame);
  if (canvas.width !== size.width) canvas.width = size.width;
  if (canvas.height !== size.height) canvas.height = size.height;
}

function setUp(gl: WebGLRenderingContext): Painter {
  const program = gl.createProgram();
  for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]] as const) {
    const shader = gl.createShader(type)!;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  for (const [name, offset] of [["p", 0], ["t", 8]] as const) {
    const at = gl.getAttribLocation(program, name);
    gl.enableVertexAttribArray(at);
    gl.vertexAttribPointer(at, 2, gl.FLOAT, false, 16, offset);
  }
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  ["Y", "U", "V"].forEach((name, unit) => {
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
    for (const wrap of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, wrap, gl.CLAMP_TO_EDGE);
    for (const filter of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, filter, gl.LINEAR);
    gl.uniform1i(gl.getUniformLocation(program, name), unit);
  });
  return (frame) => {
    fit(gl.canvas as HTMLCanvasElement, frame);
    gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight);
    const vertices = CORNERS.flatMap(([s, t]) => [2 * s - 1, 1 - 2 * t, ...sourceCoord(frame.turns, s, t)]);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(vertices), gl.DYNAMIC_DRAW);
    const { width, height } = frame;
    [frame.y, frame.u, frame.v].forEach((plane, unit) => {
      gl.activeTexture(gl.TEXTURE0 + unit);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.LUMINANCE, unit ? width >> 1 : width, unit ? height >> 1 : height, 0, gl.LUMINANCE, gl.UNSIGNED_BYTE, plane);
    });
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
  };
}

function software(canvas: HTMLCanvasElement): Painter {
  const context = canvas.getContext("2d", { alpha: false });
  const source = document.createElement("canvas");
  const sourceContext = source.getContext("2d");
  let image: ImageData | null = null;
  return (frame) => {
    if (!context || !sourceContext) return;
    const { width, height, turns } = frame;
    if (image?.width !== width || image.height !== height) {
      source.width = width;
      source.height = height;
      image = sourceContext.createImageData(width, height);
    }
    toRgba(frame, image.data);
    sourceContext.putImageData(image, 0, 0);
    fit(canvas, frame);
    context.setTransform(1, 0, 0, 1, canvas.width / 2, canvas.height / 2);
    context.rotate((turns * Math.PI) / 2);
    context.drawImage(source, -width / 2, -height / 2);
  };
}

/** Chame uma vez por canvas. `dispose` tira os ouvintes e, com o canvas já fora da tela, solta o contexto. */
export function createPainter(canvas: HTMLCanvasElement): { paint: Painter; dispose: () => void } {
  const gl = canvas.getContext("webgl", { alpha: false, antialias: false });
  if (!gl) return { paint: software(canvas), dispose: () => undefined };
  let paint = setUp(gl);
  // Placa de vídeo reiniciada: o contexto volta vazio e o programa precisa ser montado de novo.
  const lost = (e: Event) => e.preventDefault();
  const restored = () => (paint = setUp(gl));
  canvas.addEventListener("webglcontextlost", lost);
  canvas.addEventListener("webglcontextrestored", restored);
  return {
    paint: (frame) => paint(frame),
    dispose: () => {
      canvas.removeEventListener("webglcontextlost", lost);
      canvas.removeEventListener("webglcontextrestored", restored);
      // O navegador limita os contextos vivos, e a miniatura cria um a cada vez que a câmera liga.
      if (!canvas.isConnected) gl.getExtension("WEBGL_lose_context")?.loseContext();
    },
  };
}
