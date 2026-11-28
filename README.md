# SuzuRead-Resources

为多语言阅读与翻译软件 [SuzuRead](https://github.com/patcho810/SuzuRead) 提供离线词典、分词器资源及其构建工具。

词典构建产物通过本仓库的 **GitHub Releases** 分发，活动资源目录由 [`dictionary-catalog-v1`](https://github.com/patcho810/SuzuRead-Resources/releases/tag/dictionary-catalog-v1) 的 `catalog.json` 索引。

---

## 许可证与数据版权说明 (License & Attribution)

- **构建工具与脚本代码**：基于 [MIT License](./LICENSE) 协议开源。
- **语言资源与词典数据**：各词典与分词数据包的版权归各自原项目与贡献者所有，分发均遵循其原始开源协议，每个 Release 与压缩包内均随附对应的 `LICENSE.txt`：

### 1. JMdict（日语离线释义词典）

> This repository and the SuzuRead application use the [JMdict/EDICT](https://www.edrdg.org/wiki/index.php/JMdict-EDICT_Dictionary_Project) dictionary file. This file is the property of the [Electronic Dictionary Research and Development Group (EDRDG)](https://www.edrdg.org/), and is used in conformance with the Group's [licence](https://www.edrdg.org/edrdg/licence.html).

- **版权方**：James William Breen & Electronic Dictionary Research and Development Group (EDRDG)（非日英释义的版权归相应语言编纂者所有）
- **协议**：[Creative Commons Attribution-ShareAlike 4.0 International (CC BY-SA 4.0)](https://creativecommons.org/licenses/by-sa/4.0/)
- **数据来源**：`https://www.edrdg.org/pub/Nihongo/JMdict.gz`
- **定期更新机制（遵守 EDRDG 许可第 4 条）**：本仓库通过 GitHub Actions 工作流（[`.github/workflows/update-jmdict.yml`](./.github/workflows/update-jmdict.yml)）每月自动从 EDRDG 官方拉取最新 `JMdict.gz`，构建新的不可变版本 Release 并更新 `dictionary-catalog-v1` 目录；SuzuRead 客户端可在设置页检测到新版本并一键更新。

### 2. IPAdic（日语分词与形态素分析词典）

- **版权方**：Information-technology Promotion Agency, Japan (IPA) / MeCab
- **协议**：[IPAdic License](https://taku910.github.io/mecab/)

### 3. ECDICT（英语离线英汉词典）

- **上游项目**：[skywind3000/ECDICT](https://github.com/skywind3000/ECDICT)（锁定提交 `bc015ed2e24a7abef49fc6dbbb7fe32c1dadaf8b`）
- **协议**：[MIT License](https://github.com/skywind3000/ECDICT/blob/bc015ed2e24a7abef49fc6dbbb7fe32c1dadaf8b/LICENSE)

---

## 构建工具

- `tools/dictionary-pack`：校验并打包已编译的 Lindera IPAdic 目录，输出 ZIP 与 `catalog-entry.json`。
- `tools/jmdict-pack`：将官方 `JMdict.gz` 编译为 `jmdict.sqlite3`，打包输出 ZIP 与 `catalog-entry.json`。
- `tools/ecdict-pack`：纯 Python 标准库脚本，将锁定版本的 `ecdict.csv` 编译为 `ecdict.sqlite3` 并打包输出 ZIP。
- `licenses/JMdict-LICENSE.txt`：随 JMdict Release 发布的标准 EDRDG 归属与许可文本。
