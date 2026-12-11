---
default: patch
---

Space preview's videos no longer drag the whole window down: while the theater or fullscreen card covers the window the file list behind it is not laid out, a burst of frames costs one picture instead of every one of them, and a playing video reuses one GPU texture instead of the driver making a new one for every frame.

<!-- zh-TW -->
空白鍵預覽播放影片不再拖慢整個視窗：劇院或全螢幕卡片蓋住視窗時，背後的檔案清單不再排版，一次到達的多張畫格只建最後一張，播放中的影片共用一張 GPU 材質，不再每張畫格都讓驅動程式新建材質。

<!-- zh-CN -->
空格预览播放视频不再拖慢整个窗口：剧院或全屏卡片盖住窗口时，背后的文件列表不再排版，一次到达的多帧只构建最后一帧，播放中的视频共用一张 GPU 纹理，不再每帧都让驱动新建纹理。
