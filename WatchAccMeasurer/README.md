# WatchAccMeasurer

手表上的加速度计测量小工具（应用名 Acc Meter）：实时显示设备 X / Y / Z 三轴的加速度数值，最初是为 Watch GT 3 Pro 写的。

## 功能

- 启动后自动订阅加速度计，按 `game` 采样间隔刷新
- 三轴数值各保留三位小数，并按数值大小变色：绝对值小于 2 为青色，2 到 5 之间为绿色，5 以上为红色
- 点按钮可以停止或继续订阅；离开页面时自动取消订阅
- 设备不支持加速度计时给出提示
- 中英文界面文案

## 运行环境

- HarmonyOS，JS 版 UI（`.hml` / `.css` / `.js`）
- 设备类型：`phone`、`liteWearable`
- 权限：`ohos.permission.ACCELEROMETER`
- `targetSdkVersion` 6.1.0(23)，`compatibleSdkVersion` 5.1.0(18)

## 构建

用 DevEco Studio 打开工程根目录，连接设备后直接运行，或者用 Build 菜单生成 HAP。

## 目录结构

```
WatchAccMeasurer/
├── build-profile.json5
├── entry/src/main/
│   ├── config.json                      # 设备类型、权限、Ability 声明
│   ├── js/MainAbility/
│   │   ├── pages/index/                 # 唯一的页面：index.hml / index.css / index.js
│   │   └── i18n/                        # zh-CN、en-US 文案
│   └── resources/base/element/string.json   # 应用名称与描述
└── hvigorfile.ts
```
