import init, * as mixpipe from './pkg/mixpipe.js';

const statusEl = document.getElementById('status');
const outputEl = document.getElementById('output');
const canvas = document.getElementById('canvas');
const ctx = canvas.getContext('2d');

let modelLoaded = false;
let emb1 = null, emb2 = null;

function setStatus(msg) { statusEl.textContent = msg; }
function setOutput(msg) { outputEl.textContent = msg; }

// 把图片文件画到 canvas，返回 RGBA 像素与尺寸
function drawImageToCanvas(file) {
    return new Promise((resolve, reject) => {
        const img = new Image();
        img.onload = () => {
            const maxW = 240, maxH = 240;
            let w = img.width, h = img.height;
            if (w > maxW || h > maxH) {
                const s = Math.min(maxW / w, maxH / h);
                w = Math.round(w * s); h = Math.round(h * s);
            }
            canvas.width = w; canvas.height = h;
            ctx.drawImage(img, 0, 0, w, h);
            const data = ctx.getImageData(0, 0, w, h).data; // RGBA
            resolve({ pixels: data, width: w, height: h });
        };
        img.onerror = reject;
        img.src = URL.createObjectURL(file);
    });
}

async function embed(file) {
    const { pixels, width, height } = await drawImageToCanvas(file);
    const emb = await mixpipe.embed_rgba(pixels, width, height);
    return emb;
}

document.getElementById('loadBtn').addEventListener('click', async () => {
    setStatus('加载模型中…');
    try {
        await mixpipe.load_embedder('./models/mobilenetv3_embed.onnx');
        modelLoaded = true;
        setStatus('模型加载完成（576 维嵌入）。请选择图片后点击“运行嵌入”。');
    } catch (e) {
        modelLoaded = false;
        setStatus('模型加载失败：' + e);
    }
});

document.getElementById('embedBtn').addEventListener('click', async () => {
    if (!modelLoaded) { setStatus('请先加载模型。'); return; }
    const f1 = document.getElementById('img1').files[0];
    const f2 = document.getElementById('img2').files[0];
    if (!f1) { setStatus('请选择图片 1。'); return; }

    setStatus('嵌入图片 1…');
    try {
        emb1 = await embed(f1);
        setStatus('嵌入图片 1 完成，嵌入维度 ' + emb1.length);
        if (f2) {
            setStatus('嵌入图片 2…');
            emb2 = await embed(f2);
            const sim = mixpipe.cosine_similarity(emb1, emb2);
            setOutput(
                `图片1 嵌入维度: ${emb1.length}\n` +
                `图片2 嵌入维度: ${emb2.length}\n` +
                `余弦相似度: ${sim.toFixed(4)}`
            );
            setStatus('完成。');
        } else {
            const norm = Math.sqrt(emb1.reduce((s, v) => s + v * v, 0));
            setOutput(`嵌入维度: ${emb1.length}\n向量范数: ${norm.toFixed(4)}`);
            setStatus('完成（仅单图，未计算相似度）。');
        }
    } catch (e) {
        setStatus('推理失败：' + e);
        setOutput('推理失败：' + e);
    }
});

// 初始化 wasm 模块
init().then(() => {
    setStatus('wasm 模块已就绪。点击“加载模型”开始。');
}).catch((e) => {
    setStatus('wasm 初始化失败：' + e);
});
