# 飞智散热器 · 米家 Desktop 插件

在米家 Desktop 中查看飞智散热器状态和主机温度，调节 BS2 Pro 标准版的风速、灯效和底座设置。

[下载 `mijia-plugin.zip`](https://github.com/ALittlePandaMan/mijia-desktop-plugin-Flydigi-Cooler/releases/latest/download/mijia-plugin.zip) · [GitHub Releases](https://github.com/ALittlePandaMan/mijia-desktop-plugin-Flydigi-Cooler/releases)

## 安装

需要 Windows、支持蓝牙低功耗的适配器和米家 Desktop **0.1.5 或更高版本**。先在 Windows 设置中配对散热器。 [下载米家 Desktop](https://github.com/ALittlePandaMan/mijia-desktop/releases)

1. 打开 **设置 → 插件 → 商店**。粘贴本仓库或 Release 链接，再点击 **查看插件**。也可以点击 **本地上传**，选择下载的 `mijia-plugin.zip`。
2. 按界面提示确认安装，在 **已安装** 中启用插件。
3. 从 **设备** 页面打开飞智散热器。

## 支持的型号

| 型号 | 功能 |
| --- | --- |
| BS2 Pro 标准版 | 查看实际转速、输入电压、CPU 和 GPU 温度。调节固定档位、智能变频、温控曲线、RGB 灯光和底座设置。 |
| BS2 Pro EVA | 查看转速、输入电压和运行状态。 |
| BS1 | 查看实际转速、目标转速和运行状态。 |

CPU 和 GPU 温度由米家 Desktop 提供，取决于主机可用的传感器。调速档位取决于散热器当前的供电能力。

## 从源码构建

安装 Rustup 和 Python 3.11 或更高版本，在仓库根目录运行以下命令。打包脚本从源码编译 WASM，并用随附的客户端契约校验清单与最终 ZIP。

```text
cargo test --workspace --locked
cargo test --manifest-path contract/Cargo.toml --locked
python package.py
node scripts/check-package.mjs dist/flydigi-cooler/mijia-plugin.zip
```

输出文件为 `dist/flydigi-cooler/mijia-plugin.zip`。最后一条命令使用 Node.js 运行离线安装包测试。打包使用的插件契约和 Schema 来自[米家 Desktop v0.1.5](https://github.com/ALittlePandaMan/mijia-desktop/tree/v0.1.5/plugins)。

## 反馈与许可

[提交问题](https://github.com/ALittlePandaMan/mijia-desktop-plugin-Flydigi-Cooler/issues)时可以附上设备型号、供电方式和客户端版本。

插件源码采用 [MIT 许可](LICENSE)。插件图标取自飞智空间站，BS2 Pro 产品图来自飞智。飞智品牌和产品素材归各自权利人所有。本插件为独立项目。
