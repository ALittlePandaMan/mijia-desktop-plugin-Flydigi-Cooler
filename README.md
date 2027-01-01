# 飞智 BS2 Pro · 米家 Desktop 插件

通过蓝牙管理飞智 BS2 Pro 标准版的风速、温控曲线和 RGB 灯效。插件 0.1.1 使用 Plugin API v3，需要 Windows 和米家 Desktop 0.1.11 或更高版本。

## 安装

1. 在 Windows 蓝牙设置中配对散热器。
2. 打开米家 Desktop 的 **设置 → 插件 → 商店**。搜索 **飞智**，或从 [GitHub Releases](https://github.com/ALittlePandaMan/mijia-desktop-plugin-Flydigi-Cooler/releases) 下载 `mijia-plugin.zip`，选择 **本地上传**。
3. 核对权限后安装并启用插件，在 **设备** 页面打开散热器。

仍在使用旧客户端时请保留 [0.1.0](https://github.com/ALittlePandaMan/mijia-desktop-plugin-Flydigi-Cooler/releases/tag/v0.1.0)。升级客户端后需要重新安装和授权新版插件。

## 0.1.1

- 支持卡片调速和设备详情中的分挡预设、八点温控曲线及灯效设置。
- 修改预设转速后重新应用当前挡位，切换挡位后短时刷新实时转速。可选转速范围随设备上报的供电能力变化。
- 仅在识别为 BS2 Pro 标准版后开放写入。温度联动依赖可用的 CPU 或 GPU 温度读数，深度遥测服务仅适用于 Windows x64 安装版。

## 离线验证与打包

使用 Node.js、Python 3 和米家 Desktop 仓库提供的 `mijia-plugin-cli`。夹具使用模拟蓝牙和温度数据，实际硬件验证需单独进行。

```sh
node --test tests/plugin.test.mjs
python package.py flydigi-cooler
mijia-plugin-cli check dist/flydigi-cooler/mijia-plugin.zip
mijia-plugin-cli test flydigi-cooler --fixture flydigi-cooler/fixtures/offline-card.fixture.json
mijia-plugin-cli test flydigi-cooler --fixture flydigi-cooler/fixtures/offline-full.fixture.json
```

## 许可

[MIT](LICENSE)。飞智名称与标识归相应权利人所有。
