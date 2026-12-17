<a id="top"></a>

<div align="center" dir="rtl">
  <img src="assets/banner-ar.svg" alt="صوت+ (Sawt+) — هاتفك لاقط صوت لحاسوبك" width="100%">
  <h3>هاتفك، لاقط صوت لحاسوبك.</h3>
  <p>
يحوّل صوت+ هاتف أندرويد إلى لاقط صوت لاسلكي أو سلكي لحاسوب لينكس، عبر شبكة Wi‑Fi المحلية أو كابل USB. لا حساب، ولا سحابة، ولا تعقيد.
  </p>
  <p dir="ltr"><a href="README.en.md">English</a> · <b>العربية</b></p>
  <p dir="ltr">
    <a href="https://github.com/apot4711-web/sawt-plus/releases/latest"><img alt="أحدث إصدار" src="https://img.shields.io/github/v/release/apot4711-web/sawt-plus?style=for-the-badge&color=3daee9&label=release"></a>
    <img alt="الترخيص: GPLv3" src="https://img.shields.io/badge/license-GPLv3-8a5cd6?style=for-the-badge">
    <img alt="أندرويد 5.0 فأحدث" src="https://img.shields.io/badge/Android-5.0%2B-3ddc84?style=for-the-badge&logo=android&logoColor=white">
    <img alt="لينكس" src="https://img.shields.io/badge/Linux-PipeWire-ffbc00?style=for-the-badge&logo=linux&logoColor=black">
    <img alt="Wi-Fi" src="https://img.shields.io/badge/transport-Wi--Fi-1d99f3?style=for-the-badge&logo=wifi&logoColor=white">
    <img alt="USB" src="https://img.shields.io/badge/transport-USB%2FADB-3ddc84?style=for-the-badge&logo=usb&logoColor=white">
  </p>
  <p>
    <a href="#user-content-start"><b>ابدأ</b></a> ·
    <a href="#user-content-what"><b>ما هو صوت+؟</b></a> ·
    <a href="#user-content-features"><b>المزايا</b></a> ·
    <a href="#user-content-how"><b>كيف يعمل؟</b></a> ·
    <a href="#user-content-controls"><b>التحكم</b></a> ·
    <a href="#user-content-faq"><b>الأسئلة الشائعة</b></a> ·
    <a href="#user-content-advanced"><b>للمتقدّمين</b></a>
  </p>
</div>


> [!NOTE]
> هذا مشروع شخصي بُني بمساعدة الذكاء الاصطناعي. أنا مبتدئ برمجيًا، وقد طوّرته لاستخدامي الشخصي ثم نشرته على أمل أن يفيد الآخرين. ليس منتجًا تجاريًا، ولا أقدّم له دعمًا رسميًا.

---

<a id="start"></a>

## ابدأ في دقيقة

**تحتاج إلى:** لينكس مع PipeWire أو PulseAudio، وهاتف أندرويد 5.0 أو أحدث، وشبكة Wi‑Fi واحدة (أو كابل USB فقط).

1. **ثبّت التطبيق على الهاتف.** نزّل [`sawt-plus.apk`](https://github.com/apot4711-web/sawt-plus/releases/latest/download/sawt-plus.apk) وافتحه؛ اسمح للمتصفح أو مدير الملفات بالتثبيت، واختر **تثبيت على أي حال** إذا ظهر تحذير.

2. **ثبّت برنامج الحاسوب.** في الطرفية:

```bash
mkdir -p ~/.local/bin
curl -fL -o ~/.local/bin/sawt \
  https://github.com/apot4711-web/sawt-plus/releases/latest/download/sawt-linux-amd64
chmod +x ~/.local/bin/sawt
~/.local/bin/sawt version
```

إن ظهر `sawt: command not found` فأضف `~/.local/bin` إلى `PATH` (الأمر موجود في [دليل المتقدّم](docs/advanced.ar.md)).

3. **شغّل البرنامج.** `sawt web` يشغّل الخادم ويفتح الصفحة المحلية على `http://127.0.0.1:8787`.

4. **اربط الهاتف.** افتح التطبيق واضغط **تشغيل الخدمة** (امنح إذن لاقط الصوت في أول مرة)، ثم اختر الهاتف في الصفحة وأدخل الرمز المكوّن من 6 أرقام.

5. **اختر المصدر.** في إعدادات الصوت أو تطبيق الاجتماعات اختر **Sawt+** (`sawt-plus`).

> [!TIP]
> بعد الاقتران الأول يتصل الهاتف تلقائيًا في المرات القادمة. الملف التنفيذي الواحد يكفي؛ لا تحتاج إلى حزم إضافية على الحاسوب.

> [!NOTE]
> **عن USB:** الكابل لا يحتاج شبكة مشتركة ولا اقتران Wi‑Fi مسبقًا. فعّل «تصحيح USB» على الهاتف واسمح للحاسوب، ثم استخدم `sawt adb run` أو اختر الجهاز الموسوم `USB/ADB`. رمز الاقتران ما زال مطلوبًا فقط للاتصالات القادمة من تطبيق آخر على الهاتف.

> [!IMPORTANT]
> **إذا كنت تحدّث من 2.0.2 أو أقدم:** حدّث تطبيق الهاتف وبرنامج الحاسوب معاً — فالقديم والجديد لا يتواصلان. إذا رُفض الاقتران بعد التحديث، اضغط **رمز جديد** في التطبيق وأعد المحاولة.

<p align="center"><img src="assets/media/hero.png" alt="تطبيق صوت+ على الهاتف — الوضع الفاتح والداكن" width="360"></p>

---

<a id="requirements"></a>

## المتطلبات والحزم

**Wi‑Fi لا يحتاج شيئًا إضافيًا على الحاسوب** سوى برنامج لفتح المتصفح (مثل `xdg-utils`). **USB/ADB** يحتاج `adb` (Android platform-tools)، وتفعيل «تصحيح USB» على الهاتف، وأذونات udev للهاتف إن كانت توزيعتك تحتاجها. مصدر لاقط الصوت الافتراضي يحتاج **PipeWire أو PulseAudio مع `pactl`** (عادة ضمن `pulseaudio-utils`). و`avahi-browse` اختياري (بديل لاكتشاف mDNS).

أوامر التثبيت الموثقة (أوامر Debian/Ubuntu وArch وopenSUSE وAlpine موثقة؛ واختبار التشغيل داخل حاويات تلك التوزيعات مؤجل — راجع مصفوفة الدعم):

| التوزيعة | أمر التثبيت |
| --- | --- |
| Fedora | `sudo dnf install android-tools pulseaudio-utils pipewire` |
| Debian / Ubuntu | `sudo apt install adb pipewire pipewire-pulse pulseaudio-utils` |
| Arch | `sudo pacman -S android-tools pipewire pipewire-pulse libpulse` |
| openSUSE | `sudo zypper install android-tools pipewire pipewire-pulseaudio pulseaudio-utils` |
| Alpine | `sudo apk add android-tools-adb pipewire pipewire-pulse pulseaudio-utils` |

شغّل `sawt doctor` لفحص `pactl`/PipeWire/PulseAudio و`adb` و`avahi-browse` وبرنامج المتصفح والتوزيعة المكتشفة. يحافظ `sawt doctor --json` على مخطط الفحوص التسعة؛ وتتضمن التبعيات الناقصة إرشاد تثبيت واضحًا، وتعرض واجهة الويب المحلية (`GET /api/host` بصلاحية قراءة ومصادقة) حالة الحاسوب والهاتف نفسها لتنبيه USB/ADB.

### حزمة ثابتة محلية (ما قبل الإصدار، x86_64 فقط)

يمكن بناء خادم Rust كملف تنفيذي ثابت بالكامل للينكس x86_64 (musl مع mbedTLS 3.6.8 ثابت؛ بلا مفسّر ديناميكي أو مكتبات `NEEDED`). يعيد `scripts/build-linux-static.sh` إنتاج البناء من مصادر `.toolchain/` المحلية المعتمدة (مع `musl-gcc` المثبت نظاميًا)، وينشئ `scripts/package-linux.sh` الملف `dist/linux/sawt-plus-linux-x86_64.tar.gz` مع `install.sh`/`uninstall.sh` لمستوى المستخدم، ومدخل `.desktop` واحد، والأيقونات، و`SHA256SUMS`، و`LICENSE` بترخيص GPLv3، وتراخيص/إشعارات mbedTLS. يثبّت داخل مجلد المستخدم فقط (بلا root أو sudo، ولا يفعّل التشغيل التلقائي).

هذه الحزمة **محلية لما قبل الإصدار، وليست إصدارًا منشورًا**. الملفات التنفيذية المنشورة للإصدار **2.3.2** (ومنها `sawt-linux-amd64`) تبقى مبنية بـ Go. و**ARM64/aarch64 مؤجل** وغير موجود في الحزمة (لا ملف وهمي).

### مصفوفة الدعم وحالة الإثبات

| التوزيعة / العائلة | عائلة libc | نظام الإقلاع | حالة الإثبات |
| --- | --- | --- | --- |
| Fedora (الحاسوب الحالي، Fedora 45) | glibc | systemd | بُني الملف الثابت x86_64 (musl) وتحقّق على حاسوب Fedora glibc الحالي (إثبات الربط الثابت، `version`، `doctor`، `status`، جذر الواجهة/API بكوكي مؤقت، ومسار صوت محاكى معزول)؛ واختبارات glibc وfmt/clippy خضراء؛ وتحقق كشف systemd والوحدات/مدخل XDG المُولّد للقراءة فقط في XDG/HOME مؤقتين معزولين دون المساس بالخدمة الحقيقية |
| عائلة Debian / Ubuntu | glibc | systemd (وبدائل) | أوامر الحزم موثقة؛ اختبار التشغيل داخل حاوية توزيعة مؤجل بقرار المستخدم |
| Arch / Manjaro / Artix | glibc | systemd؛ وقد تستخدم Artix ‏OpenRC/runit/s6/dinit | أوامر الحزم موثقة؛ اختبار الحاوية مؤجل؛ وإثبات بيئة OpenRC/dinit مؤجل |
| openSUSE | glibc | systemd | أوامر الحزم موثقة؛ اختبار التشغيل داخل حاوية توزيعة مؤجل |
| Alpine | musl | OpenRC | الملف الثابت x86_64 مبني على musl وموجّه لها، لكن اختبار التشغيل على Alpine **لم يُجرَ** (لا حاويات بقرار المستخدم)؛ وإثبات بيئة OpenRC الفعلية مؤجل؛ ووحدة OpenRC المُولّدة مغطاة باختبارات وحدة |
| Gentoo / Chimera / Void / Devuan (بدائل) | glibc أو musl | OpenRC وdinit وrunit وs6 وSysVinit | التشغيل التلقائي يدعم systemd/OpenRC(PAM)/dinit/XDG مع أسطر يدوية لـrunit/s6/SysVinit؛ إثبات البيئة الفعلية مؤجل؛ وكشف/توليد systemd متحقق منه للقراءة فقط |
| ARM64 / aarch64 | — | — | **مؤجل بقرار المستخدم**: بلا بناء متقاطع أو اختبار qemu-user أو ملف في الحزمة |

شُغّل الملف الثابت x86_64 على حاسوب Fedora الحالي، ولم يُختبر داخل حاويات توزيعات أو على ARM64. لا يوجد ادعاء بتغطية تلك الحالات غير المتحقق منها.

### التشغيل التلقائي (اختياري، طبقة واحدة)

التشغيل التلقائي اختياري و**متوقف افتراضيًا**؛ وتثبيت التطبيق أو الملف أو الحزمة لا يفعّله أبدًا. عند `sawt autostart on` تُفعّل طبقة واحدة فقط ولا طبقتان أبدًا: **مدير مستخدم systemd** (الشائع)، ثم **خدمات مستخدم OpenRC** بوجود `pam_openrc` فقط، ثم **نسخة dinit للمستخدم**، ثم **XDG autostart** كبديل (يُتخطّى على Hyprland/sway/i3/river)، وأخيرًا **سطر يدوي**. وOpenRC وdinit وrunit وs6 وSysVinit بدائل في توزيعات مثل Gentoo وAlpine وArtix وChimera وVoid وDevuan. توجد الأسطر/الخطوات اليدوية الجاهزة للنسخ لـrunit وs6 وSysVinit في [ملاحظات خادم Rust](experiments/rust-daemon/README.md). الملفات المُولّدة لـsystemd/OpenRC/dinit/XDG تشغّل الخادم فقط (`daemon` وليس `web`) كي لا يفتح بدء الجلسة متصفحًا. كشف/توليد systemd متحقق منه؛ وإثبات بيئة OpenRC/dinit الفعلية مؤجل.

### مدخل سطح مكتب واحد وإغلاق الصفحة

التثبيتات الجديدة تنشئ **مدخل سطح مكتب مرئيًا واحدًا** (`sawt-plus.desktop`، `Name=Sawt+`، `Name[ar]=صوت+`، أيقونة `sawt-plus`) مع خمسة أحجام أيقونات hicolor وإجراءات بالزر الأيمن: **فتح الواجهة**، **إيقاف الخدمة**، و**الحالة / التشخيص**. النقر/فتح الرئيسي يشغّل الخادم فقط إن لم يكن يعمل ثم يفتح واجهة الويب؛ وقفل النسخة الواحدة يضمن أن تشغيله مرتين يبقي خادمًا واحدًا ولا يبدأ نسخة خدمة ثانية. ومدخلات التشغيل التلقائي تشغّل الخادم فقط (بلا متصفح). تُرحّل تثبيتات المدخلين القديمين بحذف `sawt-plus-start.desktop` و`sawt-plus-ui.desktop` **فقط عندما يكون محتواهما معروفًا كمدخلات صوت+**؛ ولا تُحذف ملفات المستخدم غير المتعلقة أبدًا.

إغلاق الصفحة لا يوقف لاقط الصوت؛ للإيقاف استخدم زر الإيقاف هنا (أو `sawt shutdown`).

---

<a id="what"></a>

## ما هو صوت+؟

صوت+ يحوّل هاتف أندرويد إلى لاقط صوت لحاسوب لينكس: يلتقط الصوت من الهاتف ويبثّه عبر شبكة Wi‑Fi المحلية أو كابل USB إلى برنامج صغير على الحاسوب، فيظهر كمصدر باسم `sawt-plus` تختاره في أي تطبيق اجتماعات أو تسجيل.

المشروع مبني على [`gdzx/audiosource`](https://github.com/gdzx/audiosource)، ويضيف اتصالًا تلقائيًا ذكيًا: أولوية USB/ADB عند وجود كابل مصرّح به، والعودة تلقائيًا إلى جهاز Wi‑Fi محفوظ عند فصله، مع الاقتران والاكتشاف والتحكم في مستوى الصوت وتطبيق أندرويد بتصميم Material 3. مشروع منفصل لا يستبدل التطبيق الأصلي.

---

<a id="features"></a>

## المزايا

- **Wi‑Fi محلي مشفّر:** TLS مع تثبيت الشهادة، والصوت يبقى داخل شبكتك.
- **USB/ADB بأولوية تلقائية:** كابل بلا شبكة مشتركة ولا اقتران مسبق، واتصال تلقائي عند التوصيل، وعودة تلقائية إلى Wi‑Fi المحفوظ عند فصل الكابل.
- **اقتران مرة واحدة:** رمز من 6 أرقام، ثم اتصال تلقائي.
- **تحكم كامل:** من الهاتف أو الطرفية أو صفحة ويب محلية.
- **واجهة عربية وإنجليزية** بدعم كامل للاتجاه من اليمين إلى اليسار.
- **مفتوح المصدر:** GPLv3، يبقى حرًا ومفتوحًا دائمًا.

---

<a id="how"></a>

## كيف يعمل؟

يلتقط الهاتف الصوت، ويبثّه عبر Wi‑Fi أو USB، فيستقبله الخادم ويحوّله إلى مصدر PipeWire أو PulseAudio يظهر باسم `sawt-plus`.

```text
Phone microphone
      |
      |  Wi-Fi / USB (WebSocket) - PCM 48 kHz
      v
Sawt+ daemon on Linux
      |
      |  PipeWire / PulseAudio
      v
Source: sawt-plus
      |
      v
Meeting and recording apps
```

---

<a id="controls"></a>

## التحكم

- **الهاتف:** تشغيل الخدمة وإيقافها، مستوى الصوت، ورمز اقتران جديد.
- **الطرفية:** `sawt status`، `sawt connect`، `sawt web`، `sawt disconnect`، `sawt doctor`.
- **صفحة الويب:** الحالة والأجهزة ومستوى الصوت — اختيارية، محلية، وبلا Node.js.

<p align="center"><img src="assets/media/web-ui.png" alt="صفحة صوت+ المحلية — الوضع الفاتح والداكن" width="88%"></p>

---

<a id="troubleshooting"></a>

## مشاكل شائعة

| المشكلة | ما يمكنك تجربته |
| --- | --- |
| لا يظهر الهاتف في القائمة | تأكد أن الجهازين على نفس الشبكة، واسمح للمنفذ `8765` في الجدار الناري |
| لا يظهر `sawt-plus` كمصدر صوت | تأكد أن PipeWire أو PulseAudio يعمل، ثم أعد تشغيل البرنامج |
| رمز الاقتران مرفوض | اضغط **رمز جديد** في التطبيق، ثم أدخل الرمز الجديد |
| الصوت متقطع | قرّب الهاتف من الراوتر، أو استخدم شبكة 5GHz إن أمكن |
| لا يظهر الهاتف عبر USB | تحقق من `adb devices`، وفعّل تصحيح USB ووافق على الحاسوب من الهاتف |

التفاصيل الكاملة في [دليل المستخدم المتقدّم](docs/advanced.ar.md).

---

<a id="faq"></a>

## الأسئلة الشائعة

<details>
<summary><b>هل يحتاج صوت+ إلى إنترنت؟</b></summary>
<br>
لا. يعمل بالكامل داخل شبكتك المحلية، ولا يرسل الصوت إلى أي خدمة خارجية.
</details>

<details>
<summary><b>هل يعمل الكابل وحده دون Wi‑Fi؟</b></summary>
<br>
نعم. يستخدم صوت+ تلقائيًا كابل USB/ADB المصرّح به عند وجوده، ويعود إلى اقتران Wi‑Fi محفوظ عند فصل الكابل. بالكابل لا تحتاج شبكة مشتركة ولا اقتران Wi‑Fi مسبقًا؛ فعّل «تصحيح USB» على الهاتف واسمح للحاسوب، ثم صِل الكابل. رمز الاقتران يحمي المقبس من أي تطبيق آخر على الهاتف، ولا يلزم إلا لذلك.
</details>

<details>
<summary><b>هل يعمل على ويندوز أو ماك؟</b></summary>
<br>
برنامج الحاسوب مخصّص للينكس فقط. تطبيق الهاتف يعمل على أندرويد 5.0 أو أحدث.
</details>

<details>
<summary><b>هل يحتاج الهاتف إلى روت؟</b></summary>
<br>
لا. يكفي منح التطبيق إذن لاقط الصوت عند أول تشغيل.
</details>

<details>
<summary><b>هل يعمل مع أي تطبيق؟</b></summary>
<br>
نعم. أي تطبيق يستطيع اختيار مصدر صوت من PipeWire أو PulseAudio سيرى `sawt-plus`.
</details>

---

<a id="advanced"></a>

## للمتقدّم

[دليل المستخدم المتقدّم](docs/advanced.ar.md) يغطي التثبيت اليدوي، والجدار الناري، وUSB/ADB، والتحقق من بصمات SHA-256، واختصارات سطح المكتب (`sawt desktop`)، والتشغيل مع الحاسوب (`sawt autostart`).

---

<a id="credits"></a>

## الشكر

- المشروع الأصلي: [`gdzx/audiosource`](https://github.com/gdzx/audiosource).
- [sndcpy](https://github.com/rom1v/sndcpy) للنهج الأولي في تحويل الصوت.

## الترخيص

GPLv3. راجع [LICENSE](LICENSE).


---

<div align="center" dir="rtl">
  <p>صوت+ — لاقط صوت لاسلكي مفتوح المصدر لحاسوب لينكس.</p>
  <p><a href="#user-content-top">العودة إلى الأعلى</a></p>
</div>
