# MFA

跨平台的兩步驟驗證（2FA）驗證碼 app，用法類似 Authy／Google Authenticator。支援 Android、iOS、macOS、Windows。

> iPhone、iPad 版已上架，其他平台還在測試。

## 功能

- 掃描網站提供的 QR code，或手動輸入金鑰，新增帳號
- 顯示每 30 秒更新一次的 6 位數驗證碼，點一下就複製
- 搜尋、排序帳號；帳號可以分組，不常用的收起來
- 用 Face ID／Touch ID／指紋／Windows Hello 鎖住 app（退到裝置本身的密碼）
- 金鑰加密存在裝置上；可匯出加密備份檔，換機時匯入
- 可從 Google Authenticator 的「匯出帳戶」QR code 一次匯入
- 密碼金鑰（passkey）：跟驗證碼放在同一個 vault、一起同步。macOS／iOS 透過 AutoFill 憑證提供者、Android 透過 Credential Manager（要 Android 14）；Windows 目前只存與同步，還不能用來登入

## 安裝

iPhone、iPad 在 [App Store](https://apps.apple.com/app/%EF%BD%8Dfa/id6846413478) 下載。其他平台發佈後會放在：

- macOS：App Store
- Android：Google Play 或 GitHub Releases 的 APK
- Windows：GitHub Releases 的安裝檔

## 開發

```sh
make help      # 列出所有 target
make setup     # 安裝 toolchain 元件並抓相依套件
make test      # 跑測試（目前 174 個，含 property test）
make check     # 格式、clippy、測試，等同 CI 會跑的
```

`make run` 會直接失敗，而且會一直如此：UI 是逐平台原生的，沒有哪一個跑在這台機器上。每個平台各自用自己的工具鏈建置，步驟見各自的 README：

| 目錄 | UI | 建置 | 需要 |
|---|---|---|---|
| [apple/](apple/README.md) | SwiftUI（macOS ＋ iOS 共用一份） | `./scripts/build-apple.sh` | macOS ＋ Xcode |
| [android/](android/README.md) | Compose | `./scripts/build-android.sh` | NDK ＋ cargo-ndk |
| [windows/](windows/README.md) | WinUI 3 | `windows/MFA.sln` | Windows ＋ MSBuild |

平台無關的核心已經完成並通過測試（TOTP、`otpauth://` 解析、Google Authenticator 匯入、vault 格式與加解密、備份、同步合併邏輯、密碼金鑰的 P-256 簽章與 WebAuthn 結構），細節見 [crates/mfa-core/README.md](crates/mfa-core/README.md)。

解析器全部有 property test（任意輸入不得 panic、能解析的就能原樣寫回），合併規則的可交換性與幂等性也是 property 而不是舉例。密碼金鑰的密碼學則對 [tools/passkey_ref.py](tools/) 這個獨立的 Python 參考實作逐 byte 比對——用自己的公鑰去驗自己的簽章只會驗出自我一致，驗不出順序簽反這種錯。另外有 fuzz target：

```sh
make fuzz                              # 列出 target
make fuzz TARGET=otpauth_uri SECONDS=300
```

CI 存在但**不會自己跑**（依指示沒有掛 `push` trigger），要手動啟動：

```sh
gh workflow run checks.yml                      # fmt、clippy、測試、三套 conformance
gh workflow run checks.yml -f fuzz_seconds=300  # 外加 fuzz
gh workflow run platforms.yml                   # 四個平台的建置
```

**步驟 0 的 spike 還沒做**，它需要四台實機（真的生物辨識硬體與相機），驗證項目見 [spike/README.md](spike/README.md)。

各平台 UI 透過 [crates/mfa-ffi](crates/mfa-ffi/README.md) 呼叫核心：Swift／Kotlin 用 UniFFI 產生的 binding，Windows 走 C ABI 上的 JSON 通道。

```sh
make bindings                      # 產生 Swift／Kotlin binding
./scripts/build-apple.sh --release # XCFramework（需要 macOS ＋ Xcode）
./scripts/build-android.sh         # jniLibs（需要 NDK ＋ cargo-ndk）
```

同步可以同時開多個目標（雲端硬碟資料夾、GitHub、GitLab、自架伺服器），自架伺服器見 [crates/mfa-sync-server/README.md](crates/mfa-sync-server/README.md)：只存密文、沒有帳號系統，一組 bearer token。

```sh
export MFA_SYNC_TOKEN="$(openssl rand -hex 32)"
make server
```

規格與實作計劃不進版控，放在 `temp/`（見 `temp/README.md`）。

## 贊助

贊助完全自願，不會解鎖任何功能。除了 Ko-fi，也可以用 [USDT 或 BTC](https://linzeyan.github.io/zh-tw/support/)。

<a href="https://ko-fi.com/C7A32D2NFU"><img height="36" src="https://storage.ko-fi.com/cdn/kofi6.png?v=6" alt="Buy Me a Coffee at ko-fi.com"></a>
