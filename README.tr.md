<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="media/readme/banner-still.png">
    <img src="media/readme/banner.webp" width="100%" alt="Orbit: AI at your cursor. The headline is selected, Orbit's ring opens at the pointer, and the text is translated, then a typo is fixed.">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/buihuynhhung/orbit/releases/tag/v1.9.3">1.9.3 · Sohbette MCP</a> · <a href="https://orbitcompanion.vercel.app/en/guide/#mcp-tools">MCP’yi açın ve sunucu seçin (İngilizce)</a>
</p>

<p align="center">
  <a href="../../releases/latest/download/Orbit-Companion-Setup.exe"><picture><source media="(prefers-color-scheme: dark)" srcset="media/readme/download-dark.png"><img src="media/readme/download-light.png" height="68" alt="Orbit’i Windows için indirin"></picture></a>
</p>

<p align="center">
  <a href="../../releases/latest"><img src="https://img.shields.io/github/v/release/buihuynhhung/orbit?style=flat-square&label=release" alt="Latest release"></a>
  <a href="../../actions/workflows/windows.yml"><img src="https://img.shields.io/github/actions/workflow/status/buihuynhhung/orbit/windows.yml?branch=main&style=flat-square&label=windows" alt="Windows build"></a>
  <a href="../../actions/workflows/linux.yml"><img src="https://img.shields.io/github/actions/workflow/status/buihuynhhung/orbit/linux.yml?branch=main&style=flat-square&label=linux" alt="Linux build"></a>
  <a href="../../releases"><img src="https://img.shields.io/github/downloads/buihuynhhung/orbit/total?style=flat-square&label=downloads" alt="Downloads"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%2B%20%7C%20Linux-informational?style=flat-square" alt="Windows 10 or newer, Linux">
  <img src="https://img.shields.io/badge/built%20with-Rust-b7410e?style=flat-square" alt="Built with Rust">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/buihuynhhung/orbit?style=flat-square" alt="MIT license"></a>
</p>

<p align="center"><a href="README.md">English</a> · <a href="README.vi.md">Tiếng Việt</a> · <b>Türkçe</b></p>

### Metni bir sohbet robotuna kopyalamaya gerek yok.

Metni olduğu yerde seçin, <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Space</kbd> tuşlarına basın ve istediğiniz işlemi seçin. Yanıt imlecinizin yanında açılır. Orbit tarayıcınızda, e-postalarınızda, belgelerinizde ve metin seçebildiğiniz hemen her yerde çalışır. Rust ile yazılmış küçük, yerel bir uygulamadır; ücretsizdir, hesap gerektirmez ve seçtiğiniz yapay zekâyla çalışır: Gemini, OpenAI, Anthropic, kendi bilgisayarınızda Ollama veya OpenAI uyumlu herhangi bir sunucu.

<a href="https://orbitcompanion.vercel.app/en/#orbit"><img src="media/orbit-demo.gif" width="100%" alt="Orbit’te metin seçiliyor, halka açılıyor ve yanıt yanında beliriyor"></a>

> [!NOTE]
> Bu depo [Yasine8710/orbit](https://github.com/Yasine8710/orbit) projesinin bir çatalıdır (fork). Asıl projedeki tüm özellikleri korur; masaüstü arkadaşı, sohbette ekran paylaşımı ve birkaç güvenlik değişikliği ekler ([Bu çatalın ekledikleri](#bu-çatalın-ekledikleri)). Buradaki yükleyiciler bu koddan GitHub Actions ile derlenir.

## Bir cümle, beş sonuç

Diyelim ki şu cümleyi yazım hatalarıyla birlikte seçtiniz.

> İlk modeler yıl bitmedem mağazalarda satışa çıkacak.

| | İşlem | Örnek sonuç |
|:-:|---|---|
| <img src="media/readme/icon-fix.svg" width="22" alt=""> | **Düzelt** | İlk modeller yıl bitmeden mağazalarda satışa çıkacak. |
| <img src="media/readme/icon-translate.svg" width="22" alt=""> | **Çevir** | The first models will be available in stores before the end of the year. |
| <img src="media/readme/icon-rewrite.svg" width="22" alt=""> | **Yeniden yaz** | İlk modeller yıl sonuna kadar mağazalardaki yerini alacak. |
| <img src="media/readme/icon-simplify.svg" width="22" alt=""> | **Sadeleştir** | İlk modelleri bu yıl satın alabileceksiniz. |
| <img src="media/readme/icon-explain.svg" width="22" alt=""> | **Açıkla** | Cümle, mağazaların ilk modelleri ocak ayından önce satmaya başlayacağını söylüyor. |

Windows’ta **Ctrl+Alt+V** yalnızca Orbit özgün düzenlenebilir alanı ve seçimi doğrulayabildiğinde çalışır. Kısayol sonuç kartında görünür. Diğer sonuçları **Ctrl+Alt+C** ile kopyalayın.

Ayrıca <img src="media/readme/icon-summarize.svg" width="18" alt=""> **Özetle**, <img src="media/readme/icon-synonyms.svg" width="18" alt=""> **Eş anlamlılar** ve <img src="media/readme/icon-examples.svg" width="18" alt=""> **Örnekler** işlemlerini kullanabilir, dört özel işlem ekleyebilirsiniz.

## Metin seçemediğinizde

**Görsel veya videodaki yazılar.** Halkadan <img src="media/readme/icon-ocr.svg" width="18" alt=""> **Ekran metni** işlemini seçin ve fareyi sürükleyerek yazının çevresine bir kutu çizin. Orbit metni okur. Alanı resim olarak kopyalamak için <img src="media/readme/icon-screenshot.svg" width="18" alt=""> **Ekran görüntüsü** işlemini seçin.

<img src="media/screenshots/ocr-drag.webp" width="100%" alt="Ekrandaki başlığın çevresine fareyle bir kutu çiziliyor">

**Sadece bir soru sormak istiyorsanız** <kbd>Alt</kbd> <kbd>Q</kbd> ile sohbeti açın.

<picture><source media="(prefers-color-scheme: dark)" srcset="media/readme/chat-dark.png"><img src="media/readme/chat-light.png" width="100%" alt="Orbit sohbet penceresinde bir soruyu yanıtlıyor"></picture>

## Bu çatalın ekledikleri

**Akıllı bağlam profilleri · [1.1.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.1.0).** **Ctrl+Alt+Space** ile açılan menüde kod düzenleyicinizde açıklamayı, sohbet uygulamanızda çeviriyi ilk sıraya koyabilirsiniz.

**Ayarlar → Profiller** bölümünde varsayılan olarak kapalı olan **Akıllı bağlam profilleri** seçeneğini açın. Boş bir profil oluşturun veya **Kodlama**, **Yazma** ya da **Mesajlaşma** şablonunu seçin. Şablonlara başlangıçta uygulama atanmaz. Çalışan bir uygulamayı seçin veya program adını girin. En fazla 12 eylemi sürükleyerek ya da **Alt+↑** ve **Alt+↓** ile sıralayın. Kaydettiğiniz değişiklikler menüyü bir sonraki açışınızda uygulanır.

Orbit uygulamayı yerel olarak eşleştirir. Eşleşme yoksa genel menüyü gösterir. Eşleştirme sırasında program adı veya pencere başlığı yapay zekâ sağlayıcısına gönderilmez. Bağlam paylaşımı ayrı bir ayardır. Seçtiğiniz site, program veya klavye kısayolu hemen açılır veya çalıştırılır. [İngilizce kılavuz](https://orbitcompanion.vercel.app/en/guide/#profiles).

İlk kurulumda metni seçin ve imlecin yanında halkayı açmak için **Ctrl+Alt+Space** tuşlarına basın. Karakter varsayılan olarak gizlidir. Ayarlar veya sistem tepsisinden açabilirsiniz. Güncellemeler kayıtlı tercihinizi korur.

Ayarlar’da menü stilinin yanındaki **Smart Ring** seçeneğini açın ve **Ctrl+Alt+Space** tuşlarına basın. İlk sayfada en fazla dört işlem görünür. **Daha fazla** ve **Geri** ile sayfalar arasında gezinin. Soru sormak veya metin yazdırmak için boş giriş alanını kullanın. Seçimi veya OCR metnini açıkça eklemediğiniz sürece yalnızca yazdıklarınız kullanılır. **Ctrl+Enter** ile gönderin, **Esc** ile iptal edin.

**Masaüstünde bir arkadaş.** Ekranın bir köşesinde küçük bir karakter (robot, kedi, kız veya kendi resminiz) durur. Tıkladığınızda, kullandığınız uygulamadan odağı almadan hemen üstünde bir sohbet paneli açılır. Yanıt bitince gülümser, hata olunca üzülür, 5 dakika sonra uyuklar ve günün saatine göre selam verir. Çift tıklama tam sohbet penceresini açar, sürükleyerek taşıyabilir, sağ tıklayarak gizleyebilirsiniz.

<img src="media/readme/companion-moods.png" width="100%" alt="Arkadaş robot ve kız olarak Good morning diye selam veriyor; mutlu, üzgün ve uykulu halleri">

**Sorduğunuz pencereyi görebilir.** *Let the companion see the window* açıkken uygulamayı hariç tutmadığınız ve önizlemede görüntüyü kaldırmadığınız sürece sorunuza pencerenin bir görüntüsü eklenebilir. Denetim Masası’nda "kullanıcı hesapları için neye tıklamalıyım?" ya da bir grup sohbetinde "buna nasıl yanıt vermeliyim?" sorusu ekranınızdakine göre yanıtlanır. Tıklamanız gereken düğmenin etrafına çerçeve çizer, sohbet için önerilen yanıt da **Insert into Zalo** ile mesaj kutusuna konur, siz gönderirsiniz. Paneli açıp hemen yazmak için **Alt+Shift+Space** tuşlarına basın (Ayarlar’dan değiştirilebilir). *Looking at* çipi bunu gösterir; × resmi göndermez. Bir parola kutusu odaktayken hiçbir şey gönderilmez.

**Sizin için yazabilir.** Bir terminal açıkken panelden bir komut isteyin; **Type into Command Prompt** düğmesi çıkar. Orbit komutu o pencereye yazar ve *Run commands without asking* açık değilse asla Enter’a basmaz; riskli komutlar (silme, biçimlendirme, kayıt defteri, kapatma, borular vb.) her zaman tıklamanızı bekler. Yanıttaki bir bağlantı için **Open in** tarayıcı düğmesi çıkar.

<img src="media/readme/companion-type-into.png" width="100%" alt="Arkadaş paneli cleanmgr komutuyla ve Type into Command Prompt düğmesiyle yanıt veriyor, açık ve koyu temada">

| Ayrıca yeni | Ne yapar |
|---|---|
| **Show my screen** | Sohbetteki bir düğme ekranınızın resmini bir sonraki mesaja ekler; göndermeden önce kaldırabilirsiniz. |
| **Share what I am working in** | Varsayılan olarak kapalıdır. Açıkken öndeki uygulamanın adı ve pencere başlığı uygulamayı hariç tutmadığınız veya önizlemede bu bilgileri kaldırmadığınız sürece gönderilebilir. |
| **Do it** | Bilgisayar denetimi kapalıyken de tek bir uygulamayı açabilirsiniz. Daha uzun görevlerde **Ayarlar → Ses** bölümünde bilgisayar denetimini açın, denetim modelini seçin ve Orbit harekete geçmeden önce planı inceleyin. |
| **Meşgul modelde yeniden deneme** | Sağlayıcı aşırı yüklendiğinde (503 vb.) Orbit 2 ve 5 saniye sonra yeniden sorar, sonra modelin meşgul olduğunu açıkça söyler. |
| **Sohbette MCP** | **Ayarlar → MCP** bölümünde sunuculara bağlanıp araçlara izin verin. **MCP OFF** ile normal sohbet edin. Modelin izinli araçları seçmesi için **MCP** düğmesine basın. Tek bir sunucu seçmek için iletiye @ ile başlayın. Sunucunuzun adı Composio ise `@composio okunmamış iletileri listele` yazın. Model araç tanımlarını ve sonuçlarını alır. Onaylamadan önce hedefi ve parametreleri kontrol edin. |
| **Sessiz güncelleme yok** | Asıl projenin yükleyicileri imzasız ve sessizce kurulduğu için güncelleme denetimi burada kapalıdır. Her sürümü kendiniz kurarsınız. |

Gerekçeleriyle tam liste [documentation/01-vision-and-scope.md](documentation/01-vision-and-scope.md) (bölüm 1.5) ve [parity spec](documentation/02-feature-parity-spec.md) (FK-01 – FK-10) içindedir.

## Kurulum

### Windows 10 veya 11

Orbit MSVCP140.dll, VCRUNTIME140.dll veya VCRUNTIME140_1.dll dosyasının eksik olduğunu bildirirse en güncel [Microsoft Visual C++ Redistributable (x64)](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist?view=msvc-170) paketini kurup Orbit’i yeniden açın. Bu paket hem kurulu hem de taşınabilir sürüm için gereklidir.

1. **[Orbit Companion’ı indirin](../../releases/latest/download/Orbit-Companion-Setup.exe)** ve dosyayı açın. Dosya boyutu 8 MB’tan küçüktür.
2. Yükleyici henüz dijital olarak imzalanmadığı için Windows “Windows bilgisayarınızı korudu” uyarısı gösterebilir. **Ek bilgi** seçeneğine, ardından **Yine de çalıştır** düğmesine tıklayın.
3. Saatin yanındaki Orbit simgesine çift tıklayın. **Yapay zekâ sağlayıcısı** (AI provider) bölümünü açıp bir sağlayıcı seçin.

| Sağlayıcı | Gerekenler | Ücret |
|---|---|---|
| **Gemini**, **OpenAI** veya **Anthropic** | Sağlayıcının sitesinden alacağınız bir API anahtarı | Kullanım ücreti alınabilir |
| **Ollama** | Bilgisayarınızda Ollama kurulu olmalı. Anahtar gerekmez | Ücretsizdir, çevrimdışı çalışır |
| **Özel** | LM Studio veya OpenRouter gibi OpenAI uyumlu bir sunucunun adresi | Sunucuya göre değişir |

Kurmak istemiyor musunuz? [Son sürümden](../../releases/latest) `Orbit-Companion-Portable-<sürüm>.zip` dosyasını indirin, istediğiniz bir klasöre açın ve `orbit.exe` dosyasını çalıştırın. Ayarlar, geçmiş ve anahtarlar yanındaki `data` klasöründe kalır.

### Linux

Ubuntu 22.04 veya üstü, Debian 12, Linux Mint 21 ve Fedora 40; diğer dağıtımlarda AppImage. [Son sürümden](../../releases/latest) x86_64 veya aarch64 için `.deb`, `.rpm`, AppImage ya da `.tar.gz` indirin. Bilgisayar denetimi X11 ve GNOME Wayland’da çalışır.

## Kısayollar

| Tuşlar | İşlev |
|---|---|
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Space</kbd> | Seçili metin için halkayı açar |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>V</kbd> | Doğrulanmış seçimi kısayol gösterildiğinde değiştirir (Windows) |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>C</kbd> | Yanıtı kopyalar |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>F</kbd> | Devam sorusu sormanızı sağlar |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>T</kbd> | Metni çevirip sesli okur |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>R</kbd> | Seçili metni sesli okur |
| <kbd>Alt</kbd> <kbd>Q</kbd> | Sohbeti açar |
| <kbd>Esc</kbd> | Kapatır |

Kısayolları Ayarlar’dan değiştirebilirsiniz.

## Bilgisayarınızdan hangi veriler gönderilir?

**Ayarlar → Gizlilik** metin işlemleri, takip soruları, Chat ve Companion için geçerlidir. **Gerektiğinde sor** (varsayılan), bu bilgisayardaki isteklere izin verir ve yerel ağ dahil her yeni uzak sunucu ve bağlantı noktası için bir kez sorar. **Her zaman sor** her isteği önizler. **Her zaman kabul et** yeni sunuculara da sormadan gönderir ve yeni izin kaydetmez. Eski **Remote requests only** ayarı güncellemede **Her zaman sor** olur. Tek bir isteği incelemek için **Ctrl+Enter** tuşlarına basın. Sohbet geçmişini başka bir hedefe aktarmak yine onay gerektirir. **Gelişmiş ayarlar** bölümünde paylaşımı yönetebilir, uygulamaları hariç tutabilir ve izinleri kaldırabilirsiniz.

**Voice Companion · [1.6.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.6.0)** — Companion panelinde **Voice** düğmesine basın. Sesin, sohbetin ve yanıtların nereye gideceğini kontrol edip **Single turn** veya **Continuous** seçin. Soruyu bitirmek için yarım saniye duraklayın. **Interrupt** yanıtı durdurduktan sonra mikrofonu açar. **Mute** mikrofonu siz açana kadar kapalı tutar. **End**, Esc veya paneli kapatmak oturumu bitirir. Pencereler paylaşılmaz ve sesli sohbetler geçmişe kaydedilmez. Çevrimdışı kullanım için yerel tanıma, yerel sohbet sunucusu ve çevrimdışı sistem sesi seçin.

**Smarter Computer Use · [1.7.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.7.0)** — Bilgisayar kontrolü ekran görüntüsü yerine Windows UI Automation ve Linux AT-SPI denetimlerini tercih eder, yer değiştiren hedefleri ve adım sonrası etkileri parola veya alan içeriğini dışarı çıkarmadan doğrular, Gizlilik dışlamalarına uyar, onaylanan yan etkileri sessizce tekrarlamaz ve odak çalmayan ilerleme kartında Duraklat/Devam et (`Ctrl+Alt+P`), odak değişiminde yeniden doğrulama ve İptal sunar.

**Offline Voice · 1.5.0 (Yerel dikte ve okuma sesleri).** **Ayarlar → Ses** bölümünde mikrofon tanıması yanıt işleme ve sesli okumadan ayrıdır. Yerel tanıma, SHA-256 doğrulamalı iki yuvalı depolamada `whisper.cpp` ve `whisper-small-q5-1` (`ggml-small-q5_1.bin`, `181.3 MiB`, MIT) paketini açık **Download**, **Cancel**, **Retry**, **Select** ve **Remove** işlemleriyle kullanır. Ayarları açmak indirme başlatmaz ve Local seçili veya eksik olduğunda otomatik bulut geri dönüşü yapılmaz. Sesli okuma yalnızca yerel olarak işaretlenmiş sistem seslerini (`localService === true`) ve her biri ayrı ses kimliği ile DPAPI/Secret Service anahtarına sahip Gemini, OpenAI, ElevenLabs, Fish Audio ve VieNeu sağlayıcılarını listeler. Bulut ses listeleri yalnızca açık yenilemede yüklenir; **Translate and read** çeviri rotasını ayrı onaylar ve bulut önizleme veya sesli yanıt öncesinde sağlayıcıyı, metin kapsamını ve olası ücretleri belirten onay istemi gösterilir. Linux’ta Orbit, Speech Dispatcher seslerini yerel kabul eder. Hassas metinleri seslendirmeden önce yapılandırdığınız konuşma motorunun çevrimdışı çalıştığını doğrulayın.

**Conversation History · [1.4.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.4.0) (Sohbet Geçmişi ve Geçici Sohbet).** Tam sohbet metinleri için isteğe bağlı yerel depolama: yeni kurulumlarda ve yükseltmelerde varsayılan olarak kapalıdır ve işlem geçmişinden ayrı tutulur (`chat-history.json`, atomik yazım, Linux’ta `0o600` izinleri). **Ayarlar → Geçmiş** bölümünden **Save chat conversations** seçeneğini açarak Chat başlığındaki **History** çekmecesinden sohbetleri arayabilir, devam ettirebilir, yeniden adlandırabilir, sabitleyebilir ve silebilirsiniz (7, 30, 90 gün veya silinene kadar saklama; sabitlenen sohbetler siz silene kadar kalır). Geçmişi açmak önceki açık sohbetleri geriye dönük kaydetmez; **Temporary** sohbet ise geçmiş açıkken bile hiçbir zaman kaydedilmez. Ham ekler, ekran görüntüleri, ses kayıtları, API anahtarları ve özel sunucu URL yolları diske yazılmaz. Kayıtlı bir sohbeti açmak ağ isteği göndermez; farklı bir hedefte devam ederken 1.3.0’ın yerel-uzak uyarısı, boş bağlam varsayılanı ve tek seferlik aktarım incelemesi uygulanır.

**Model Freedom · [1.3.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.3.0) (AI Model Switcher).** Genel Ayarları veya işlem başına yönlendirmeleri değiştirmeden doğrudan Chat başlığından yapılandırılmış bir sağlayıcı ve model seçin. Seçiciyi açmak yalnızca yerel yapılandırmayı okur; yalnızca açıkça **Refresh models** düğmesine bastığınızda Ollama veya Özel sunucunuz sorgulanır. Hedef değiştirirken yerel modelden uzak hedefe geçişte uyarı gösterilir, varsayılan olarak boş bağlamla başlanır (önceki mesajlar ve ekler tutulur), her hedefin geçmişi ayrı kalır ve önceki mesajları veya ekleri yeni hedefe aktarmadan önce tek seferlik inceleme gerekir. Model seçimi yalnızca geçerli sohbet oturumu boyunca bellekte tutulur.

Hedefi ve modeli kontrol edin. İsteğe bağlı bilgilerin veya eklerin işaretini kaldırın. Send yalnızca bu isteğe izin verir. Esc iptal eder. Hariç tutulan uygulamaların adı, pencere başlığı ve Companion pencere görüntüsü otomatik olarak paylaşılmaz. Seçili metin ve tam ekran görüntüsü yine de özel bilgiler içerebilir. Show my screen öncesinde hassas pencereleri gizleyin. Ses ve bilgisayar denetimi ayrı izinler kullanır. Metin istekleri yönlendirmeleri izlemediği için doğrudan hedef URL’yi girin.

| Veri veya özellik | Nereye gönderilir? |
|---|---|
| **Metniniz** | Yalnızca bir işlem seçtiğinizde seçtiğiniz yapay zekâ sağlayıcısına gönderilir. Ollama ile bilgisayarınızda kalır. |
| **API anahtarınız** | Bilgisayarınızda şifreli olarak saklanır. Yalnızca ait olduğu sağlayıcıya gönderilir. |
| **Ekran metni ve ekran görüntüsü** | Bu işlemlerde görüntü gönderilmez. Orbit yazıları bilgisayarınızda okur. |
| **Sesiniz** | Sesli komutlar varsayılan olarak kapalıdır. **Ayarlar → Ses** tanıma ve sesli okumayı ayırır. Varsayılan Gemini kalır; **Local (`whisper.cpp`)** seçeneği, açık indirme sonrasında `ggml-small-q5_1.bin` (`181.3 MiB`, MIT) modelini otomatik bulut geri dönüşü olmadan cihazınızda çalıştırır. Okuma; çevrimdışı sistem seslerini (`localService === true`) ve ayrı anahtarlı, onay istemli Gemini, OpenAI, ElevenLabs, Fish Audio ve VieNeu seslerini destekler. |
| **Bilgisayar denetimi** | Deneyseldir ve varsayılan olarak kapalıdır. 1.8.0 sürümünde denetim modelini **Ayarlar → Ses** bölümünde ayrı seçebilirsiniz. Varsayılan model Gemini’dir. Seçtiğiniz sağlayıcı görevi ve gerektiğinde denetim adlarını veya ekran görüntüsünü alır. Özel sunucuya ekran görüntüsü gönderilmez. Ollama yalnızca model görsel desteği bildirirse ekran görüntüsü alır. |
| **Üzerinde çalıştığınız şey** | Varsayılan olarak kapalıdır. Share what I am working in açıksa öndeki uygulamanın adı ve pencere başlığı uygulamayı hariç tutmadığınız veya önizlemede bu bilgileri kaldırmadığınız sürece yapay zekânıza gönderilebilir. |
| **Sohbette ekranınız** | Yalnızca Show my screen ve ardından Send düğmesine bastığınızda. Görüntü seçtiğiniz yapay zekâya gönderilir. |
| **İzleme** | Yok. Bu çatal güncelleme denetimi yapmaz. |

<details>
<summary>Diğer ayrıntılar</summary>
<br>

- Orbit seçili metni okumak için kısa süreliğine kopyalar, ardından panonun önceki içeriğini geri yükler. Bir pano yöneticisi bu kopyayı kaydedebilir.
- Başlamadan önce sesinizi alacak tanıma hizmetini, konuşmayı alacak sohbet modelini ve yanıtları okuyacak hizmeti kontrol edin. Bulut hizmetleri ücret alabilir. Hedef değiştiğinde oturum sona erer.
- Geçmiş varsayılan olarak kapalıdır. Açarsanız sonuçlar 7 gün boyunca bilgisayarınızda saklanır.
- Bilgisayar denetimi parola alanlarına yazı yazmaz.

</details>

## Sürümler

GitHub Actions, `main` dalındaki uygun kod değişikliklerini test eder ve Windows ile Linux için paketler. 1.9.0’dan sonra her otomatik sürümde son sayı artar. Her sürümde `SHA256SUMS` dosyası ve birleştirilen çekme isteklerinin listesi bulunur. Yalnızca belgeleri veya `src/site/` dizinini değiştirmek yeni bir uygulama sürümü yayımlamaz. Sonraki sürümü denemek için [release iş akışında](../../actions/workflows/release.yml) **auto** seçeneğini seçin ve **dry_run** kutusunu işaretli bırakın.

Bu çatal kendini güncellemez. Güncellemek için yeni sürümü eskisinin üzerine kurun veya taşınabilir klasördeki `orbit.exe` dosyasını değiştirin.

## Kaynaktan derleme

Rust (stable) gerekir. Windows’ta MSVC araç zincirini kullanın; Ubuntu veya Debian’da [CONTRIBUTING](CONTRIBUTING.md#set-up) içindeki kütüphaneleri kurun.

```
cd src
cargo test --workspace
cargo build --release -p orbit-app
cargo build --release -p orbit-setup   # Windows yükleyicisi
```

Yükleyici `src/target/release/Orbit-Companion-Setup.exe` konumunda oluşturulur. Taşınabilir ZIP için `orbit-app` derlendikten sonra deponun kök dizininde `python scripts/portable_zip.py` komutunu çalıştırın. Orbit’in nasıl çalıştığını [belgelerden](documentation/) öğrenebilirsiniz.

## Sık sorulan sorular

<details>
<summary><b>Kısayola bastığımda hiçbir şey olmuyor.</b></summary>
<br>

Önce bir metin seçin. Orbit, yönetici olarak çalışan uygulamalardaki metinleri okuyamaz.

</details>

<details>
<summary><b>Hangi dilleri destekliyor?</b></summary>
<br>

Orbit 111 dile çeviri yapar. Arayüz için İngilizce, Fransızca, İspanyolca, Almanca, Arapça, Farsça, Türkçe ve Basitleştirilmiş Çince seçenekleri bulunur. Türkçeyi seçmek için **Ayarlar → Genel → Arayüz dili** (Settings → General → Interface language) bölümünü açın.

</details>

<details>
<summary><b>Gemini “The model is busy right now” diyor.</b></summary>
<br>

Model Google tarafında aşırı yüklü. Biraz bekleyin veya **Yapay zekâ sağlayıcısı** bölümünden başka bir model seçin.

</details>

<details>
<summary><b>Asıl Orbit kurulu. Bu çatala geçebilir miyim?</b></summary>
<br>

Evet. Eskisini kapatın ve bu çatalın yükleyicisini çalıştırın. İkisi aynı ayar klasörünü kullanır, anahtarlarınız ve ayarlarınız kalır.

</details>

## Katkı

Bir sorunla mı karşılaştınız veya bir fikriniz mi var? [GitHub’da bildirin](../../issues). Katkıda bulunmak için [CONTRIBUTING](CONTRIBUTING.md) sayfasına bakın (İngilizce). Pull request’ler GitHub Actions ile Windows ve Linux’ta denetlenir. Bir güvenlik sorunu mu buldunuz? [SECURITY](.github/SECURITY.md) sayfasındaki gibi gizlice bildirin. Herkes [davranış kurallarına](.github/CODE_OF_CONDUCT.md) uyar.

## Emeği geçenler ve lisans

Orbit’i [Yasine8710](https://github.com/Yasine8710/orbit) oluşturdu; bu çatalın bakımını [buihuynhhung](https://github.com/buihuynhhung) yapıyor. [MIT lisansı](LICENSE) altında açık kaynaktır.
