# mos_线性擦除 / mos_linearwipe

EffectCraft 外部效果辅助程序（`mos.linearwipe`，分类 `MOS 形变 / MOS Deform`）。

- 对应 AE 原插件：BCC+线性擦除 (`BCC_LINEARWIPE`)
- 状态：**v1.0.0 已实现**（纯 Rust 渲染内核 + EffectCraft Protocol v1 / API 2 外部助手 + 端到端测试）
- 许可：Apache-2.0（见 `LICENSE`）

## 功能与算法

- **定向投影擦除**：按图层定向投影范围 `[-half_proj, +half_proj]` 计算有向距离，并自动扩展 `wave_amp + feather/2 + epsilon` 余量，确保任意角度、任意羽化与波浪幅度下 `completion = 0%` 完全显示、`completion = 100%` 完全擦除（无残留）。
- **角度方向约定（AE / BCC+ 标准顺时针）**：屏幕坐标 `+X` 向右、`+Y` 向下，擦除推进法线 `dir = (sin(θ), -cos(θ))`：
  - `0°`：水平边，**下 → 上**擦除
  - `90°`（默认）：垂直边，**左 → 右**擦除
  - `45°`：对角边，**左下 → 右上**擦除
  - `180°`：水平边，**上 → 下**擦除
  - `270° / -90°`：垂直边，**右 → 左**擦除
- **抗锯齿羽化**：平滑 Hermite `smoothstep` 羽化过渡（`feather = 0` 时保留 1 px 抗锯齿）。
- **双层边缘高光（支持溢出到擦除区）**：以亮核 + 柔光晕双层衰减叠加至擦除边界；在擦除区保留非零预乘 Alpha（`max(r, g, b)`），避免 EffectCraft `over` 合成器丢弃高光；受原始图层 Alpha 门控，不在空白透明区域产生孤立光条；在 `0%` / `100%` 端点平滑消隐。
- **动态波浪 / 锯齿边缘**：支持正弦波（Sine）、三角波（Triangle）与三倍频确定性锯齿噪波（Jagged Noise），频率按定向擦除边长度归一化，速度由图层 `time` 驱动。
- **工程细节**：`std::thread::scope` 多线程按行带并行渲染；预乘 RGBA `f32`、保留 HDR（RGB > 1.0）、`NaN`/`Inf` 净化；`mix = 0%` 位级无损直通；`padding = false`。

## 参数列表（12 项 / 15 flat slots）

| 分组 | 参数 ID | 中文 / 英文 | 类型 | 默认值 | 说明 |
|---|---|---|---|---|---|
| 顶层 | `completion` | 过渡完成 % / Completion % | slider | `35.0` | `0..100` |
| 顶层 | `angle` | 擦除角度 / Wipe Angle | angle | `90.0` | 度（见方向约定） |
| 顶层 | `feather` | 羽化 px / Feather px | slider | `20.0` | `0..400`，按 `scale` 缩放 |
| 边缘高光 / Edge Glow | `edge_glow_width` | 高光宽度 px / Edge Glow Width px | slider | `0.0` | `0..200`，按 `scale` 缩放 |
| 边缘高光 / Edge Glow | `edge_glow_intensity` | 高光强度 % / Edge Glow Intensity % | slider | `100.0` | `0..400` |
| 边缘高光 / Edge Glow | `edge_glow_color` | 高光颜色 / Edge Glow Color | color | `[1.0, 0.72, 0.28, 1.0]` | RGBA（A 调节强度） |
| 波浪边缘 / Wave Edge | `wave_amp` | 波浪幅度 px / Wave Amplitude px | slider | `0.0` | `0..200`，按 `scale` 缩放 |
| 波浪边缘 / Wave Edge | `wave_freq` | 波浪频率 / Wave Frequency | slider | `6.0` | `0..40`（沿擦除边周期数） |
| 波浪边缘 / Wave Edge | `wave_speed` | 波浪速度 (周/秒) / Wave Speed (cyc/s) | slider | `0.0` | `-20..20`（由 `time` 驱动） |
| 波浪边缘 / Wave Edge | `wave_shape` | 波浪形状 / Wave Shape | popup | `0` | Sine / Triangle / Jagged Noise |
| 输出 / Output | `invert` | 反转擦除 / Invert | checkbox | `false` | 交换保留与擦除区域 |
| 输出 / Output | `mix` | 总体混合 % / Mix % | slider | `100.0` | `0..100`（`0` 位级直通） |

## 目录结构

```text
mos_线性擦除/
  helper/
    Cargo.toml
    Cargo.lock
    src/
      engine.rs     纯 Rust 渲染内核（无 serde_json / std::io / lang 依赖）+ 单元测试
      manifest.rs   API 2 manifest、flat 参数索引与解析 + 校验测试
      lang.rs       mos-suite.json 与环境变量双语本地化
      i18n.json     中/英双语词表
      main.rs       EffectCraft Helper Protocol v1 壳
  tools/
    test_helper.py  协议 / 本地化 / 像素数值 / 样例 PNG / effectcraft-cli E2E 验证脚本
  tests/            测试目录（tests/out/ 不入库）
```

## 构建与验证

```bash
# 单元测试
cargo test --manifest-path helper/Cargo.toml --offline

# 发布构建
cargo build --release --manifest-path helper/Cargo.toml --offline
mkdir -p dist
cp helper/target/release/effectcraft-helper-mos-linearwipe dist/effectcraft-helper-mos-linearwipe
chmod +x dist/effectcraft-helper-mos-linearwipe

# 协议、算法与 effectcraft-cli 端到端测试
python3 tools/test_helper.py dist/effectcraft-helper-mos-linearwipe
```

测试输出样例 PNG 保存在 `tests/out/`（已被 `.gitignore` 忽略）。

## 许可

Apache-2.0，见 `LICENSE`。
