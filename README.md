<a id="top"></a>

<div align="center" dir="rtl">
  <img src="assets/banner-ar.svg" alt="صوت+ — لاقط صوت لهاتفك" width="100%">
  <p>هاتفك، لاقط صوت لحاسوبك — عبر شبكة Wi-Fi المحلية أو كابل USB.</p>
  <h3 dir="ltr"><a href="README.en.md"><b>English</b></a> · <b>العربية</b></h3>
  <p dir="ltr">
    <img alt="الإصدار 3.0.0" src="https://img.shields.io/badge/version-3.0.0-3daee9?style=for-the-badge">
    <img alt="الترخيص: GPLv3" src="https://img.shields.io/badge/license-GPLv3-8a5cd6?style=for-the-badge">
    <img alt="أندرويد 5.0 فأحدث" src="https://img.shields.io/badge/Android-5.0%2B-3ddc84?style=for-the-badge&logo=android&logoColor=white">
    <img alt="لينكس x86_64" src="https://img.shields.io/badge/Linux-x86__64-ffbc00?style=for-the-badge&logo=linux&logoColor=black">
  </p>
  <p>
    <a href="#user-content-start"><b>ابدأ</b></a> ·
    <a href="#user-content-requirements"><b>المتطلبات</b></a> ·
    <a href="#user-content-usage"><b>الاستخدام</b></a> ·
    <a href="#user-content-problems"><b>مشاكل شائعة</b></a> ·
    <a href="#user-content-privacy"><b>الخصوصية</b></a> ·
    <a href="#user-content-devs"><b>للمطوّرين</b></a>
  </p>
</div>

> [!NOTE]
> هذا مشروع شخصي بُني بمساعدة الذكاء الاصطناعي. أنا مبتدئ برمجيًا، طوّرته لاستخدامي الشخصي ثم نشرته على أمل أن يفيد الآخرين. ليس منتجًا تجاريًا، ولا أقدّم له دعمًا رسميًا.

---

<a id="what"></a>

## ما هو صوت+؟

صوت+ يحوّل هاتف أندرويد إلى لاقط صوت لحاسوب لينكس: يلتقط الصوت من الهاتف ويرسله عبر شبكة Wi-Fi المحلية أو كابل USB، فيظهر على الحاسوب كمصدر صوت باسم **Sawt+** (<span dir="ltr"><code>sawt-plus</code></span>) تختاره في أي تطبيق اجتماعات أو تسجيل.

**ما تحتاجه:** هاتف أندرويد 5.0 أو أحدث؛ حاسوب لينكس x86_64 مع PipeWire أو PulseAudio ومتصفح ويب؛ وشبكة Wi-Fi محلية مشتركة بين الهاتف والحاسوب (بلا حاجة إلى كابل أو <span dir="ltr"><code>adb</code></span>) أو كابل USB مع تمكين «تصحيح USB» وتثبيت <span dir="ltr"><code>adb</code></span> (بلا حاجة إلى شبكة مشتركة). لا يحتاج صوت+ إلى root ولا إلى حساب ولا إلى إنترنت لنقل الصوت.

---

<a id="start"></a>

## التثبيت وأول استخدام

### ثبّت تطبيق الهاتف

نزّل [ملف التطبيق المباشر](https://github.com/apot4711-web/sawt-plus/releases/latest/download/sawt-plus.apk) (الاسم <span dir="ltr"><code>sawt-plus.apk</code></span>) ثم افتح الملف على الهاتف. اسمح للمتصفح أو مدير الملفات بالتثبيت من هذا المصدر، واختر **تثبيت على أي حال** إذا ظهر تحذير. بعد التثبيت افتح تطبيق **صوت+**.

### ثبّت برنامج الحاسوب

**الطريقة الأولى — الحزمة الجاهزة:** نزّل الحزمة <span dir="ltr"><code>sawt-plus-linux-x86_64.tar.gz</code></span> من [صفحة الإصدارات](https://github.com/apot4711-web/sawt-plus/releases/latest) (أو من رابط المشاركة الذي وصلك)، ثم استخرجها وشغّل المثبّت من داخل مجلدها:

```bash
tar xf sawt-plus-linux-x86_64.tar.gz
cd sawt-plus-linux-x86_64
./install.sh
```

المثبّت يثبّت الملفات داخل مجلد المستخدم فقط، بلا root أو sudo، ولا يفعّل التشغيل التلقائي.

**الطريقة الثانية — ملف واحد عبر الطرفية:** يمكنك تنزيل الملف التنفيذي مباشرة ثم تثبيت مدخل قائمة التطبيقات:

```bash
mkdir -p ~/.local/bin
curl -fL -o ~/.local/bin/sawt \
  https://github.com/apot4711-web/sawt-plus/releases/latest/download/sawt-linux-amd64
chmod +x ~/.local/bin/sawt
~/.local/bin/sawt desktop install
```

إن ظهرت <span dir="ltr"><code>sawt: command not found</code></span> فاستخدم <span dir="ltr"><code>~/.local/bin/sawt</code></span> بدلًا من <span dir="ltr"><code>sawt</code></span>، أو أضف <span dir="ltr"><code>~/.local/bin</code></span> إلى <span dir="ltr"><code>PATH</code></span>. الطرفية مطلوبة للتثبيت فقط؛ بعد ذلك افتح **صوت+** (Sawt+) من قائمة التطبيقات، ولا تحتاج إلى الطرفية.

### شغّل تطبيق الهاتف

افتح تطبيق **صوت+** واضغط **تشغيل الخدمة**، ثم اسمح للتطبيق باستخدام لاقط صوت الهاتف، واترك الخدمة تعمل.

### افتح صوت+ على الحاسوب

افتح **صوت+** (Sawt+) من قائمة التطبيقات. أول فتح يشغّل خدمة الحاسوب ويفتح الصفحة المحلية في المتصفح. لا تحتاج إلى الطرفية بعد التثبيت.

### اتصل عبر Wi-Fi أولًا

<div dir="rtl">

1. وصّل الهاتف والحاسوب بشبكة Wi-Fi المحلية نفسها. لا تحتاج إلى كابل أو <span dir="ltr"><code>adb</code></span> لاتصال Wi-Fi.
2. في الصفحة المحلية اختر الهاتف من قائمة الأجهزة.
3. أدخل رمز الاقتران المكوّن من 6 أرقام الظاهر في تطبيق الهاتف (أرقام من 0 إلى 9)، ثم اضغط **اقتران**.
4. بعد الاقتران الأول يتصل الهاتف تلقائيًا في المرات القادمة.

</div>

### اتصل عبر كابل USB

<div dir="rtl">

1. فعّل «تصحيح USB» على الهاتف: **الإعدادات ← حول الهاتف ← اضغط «رقم البناء» 7 مرات ← خيارات المطوّر ← تصحيح USB**.
2. ثبّت <span dir="ltr"><code>adb</code></span> على الحاسوب إن لم يكن مثبتًا؛ انظر [المتطلبات وأوامر الحزم](#user-content-requirements) بالأسفل.
3. صِل الهاتف بالحاسوب بكابل USB، واسمح للحاسوب على الهاتف عندما يظهر الطلب.
4. لا تحتاج إلى شبكة Wi-Fi مشتركة لاتصال USB.

</div>

يفضّل صوت+ تلقائيًا الكابل المصرّح به عند توصيله، ويعود تلقائيًا إلى شبكة Wi-Fi المحفوظة عند فصل الكابل. لا يوجد إعداد لاختيار وسيلة الاتصال. إذا لم تكن خدمة تطبيق الهاتف تعمل، افتح التطبيق واضغط **تشغيل الخدمة**.

---

<a id="requirements"></a>

## المتطلبات وأوامر الحزم

يحتاج تشغيل لاقط الصوت إلى PipeWire أو PulseAudio مع الأمر <span dir="ltr"><code>pactl</code></span>، ويحتاج اتصال USB إلى <span dir="ltr"><code>adb</code></span>. الأوامر التالية موثّقة، وقد تختلف أسماء الحزم بين الإصدارات والتوزيعات.

<!-- ملاحظة: ترتيب الأعمدة معكوس في المصدر عمدًا ليظهر عمود التوزيعة على اليمين عند العرض من اليمين إلى اليسار. -->

| أمر تثبيت حزم الصوت | التوزيعة |
| --- | --- |
| <span dir="ltr"><code>sudo dnf install pipewire pulseaudio-utils</code></span> | Fedora |
| <span dir="ltr"><code>sudo apt install pipewire pipewire-pulse pulseaudio-utils</code></span> | Debian / Ubuntu |
| <span dir="ltr"><code>sudo pacman -S pipewire pipewire-pulse libpulse</code></span> | Arch |
| <span dir="ltr"><code>sudo zypper install pipewire pipewire-pulseaudio pulseaudio-utils</code></span> | openSUSE |
| <span dir="ltr"><code>sudo apk add pipewire pipewire-pulse pulseaudio-utils</code></span> | Alpine |

<!-- ملاحظة: ترتيب الأعمدة معكوس في المصدر عمدًا ليظهر عمود التوزيعة على اليمين عند العرض من اليمين إلى اليسار. -->

| أمر تثبيت adb | التوزيعة |
| --- | --- |
| <span dir="ltr"><code>sudo dnf install android-tools</code></span> | Fedora |
| <span dir="ltr"><code>sudo apt install adb</code></span> | Debian / Ubuntu |
| <span dir="ltr"><code>sudo pacman -S android-tools</code></span> | Arch |
| <span dir="ltr"><code>sudo zypper install android-tools</code></span> | openSUSE |
| <span dir="ltr"><code>sudo apk add android-tools-adb</code></span> | Alpine |

أداة <span dir="ltr"><code>avahi-browse</code></span> اختيارية وتساعد على اكتشاف الهاتف (غالبًا ضمن <span dir="ltr"><code>avahi-tools</code></span> على Fedora و<span dir="ltr"><code>avahi-utils</code></span> على Debian وUbuntu).

---

<a id="usage"></a>

## كيفية الاستخدام

<div dir="rtl">

- افتح الصفحة المحلية في المتصفح، أو استخدم مدخل **صوت+** من قائمة التطبيقات مرة أخرى لفتحها.
- من الصفحة اختر الهاتف إن لزم، وتحقّق من الاتصال، واضبط مستوى الصوت، واكتم لاقط الصوت، أو اقطع الاتصال.
- في تطبيق الاجتماعات أو التسجيل (مثل Zoom أو Meet أو أي تطبيق آخر) اختر مصدر الصوت **Sawt+** (<span dir="ltr"><code>sawt-plus</code></span>).
- اضبط مستوى الصوت في مكان واحد فقط (الهاتف أو الحاسوب)، لأن المستويين يتضاعفان. ويمكنك الكتم من الواجهة.
- إغلاق صفحة المتصفح لا يوقف الخدمة. لإيقاف الخدمة استخدم زر الإيقاف في الواجهة (زر الطاقة) أو أوقفها من تطبيق الهاتف.
- خيار **التشغيل مع الحاسوب** في الإعدادات متوقف افتراضيًا، ويمكنك تفعيله إن أردت.

</div>

---

<a id="problems"></a>

## مشاكل شائعة

<!-- ملاحظة: ترتيب الأعمدة معكوس في المصدر عمدًا ليظهر عمود المشكلة على اليمين عند العرض من اليمين إلى اليسار. -->

| ما يمكنك تجربته | المشكلة |
| --- | --- |
| تأكد أن الهاتف والحاسوب على شبكة Wi-Fi المحلية نفسها، واسمح للمنفذ <span dir="ltr"><code>8765</code></span> في جدار الحماية، ثم اضغط **بحث في الشبكة** أو أعد فتح الصفحة. | لا يظهر الهاتف في الصفحة |
| تأكد أن PipeWire أو PulseAudio يعمل، واختر **Sawt+** كمصدر افتراضي من إعدادات الصوت في النظام. | لا يظهر مصدر <span dir="ltr"><code>sawt-plus</code></span> |
| اضغط **رمز جديد** في تطبيق الهاتف وأدخل الرمز الجديد. | رُفض رمز الاقتران أو انتهت صلاحيته |
| قرّب الهاتف من الراوتر، أو استخدم شبكة 5 GHz إن أمكن، أو استخدم كابل USB. | الصوت متقطع |
| فعّل تصحيح USB واسمح للحاسوب على الهاتف، وتحقق من <span dir="ltr"><code>adb devices</code></span>. | الهاتف لا يظهر عبر USB |
| افتح صوت+ من قائمة التطبيقات، أو شغّل <span dir="ltr"><code>sawt web</code></span> من الطرفية. | الصفحة تطلب رمز الوصول المحلي |
| أضف <span dir="ltr"><code>~/.local/bin</code></span> إلى <span dir="ltr"><code>PATH</code></span> أو استخدم <span dir="ltr"><code>~/.local/bin/sawt</code></span>. | تظهر <span dir="ltr"><code>sawt: command not found</code></span> (لمن يستخدم الطرفية) |

تفاصيل أكثر في [دليل المستخدم المتقدّم](docs/advanced.ar.md).

---

<a id="privacy"></a>

## الخصوصية والأمان

<div dir="rtl">

- لا حساب ولا سحابة ولا حاجة إلى إنترنت لنقل الصوت.
- يبقى الصوت على شبكتك المحلية أو على كابل USB.
- اتصال Wi-Fi مشفّر باستخدام TLS مع تثبيت شهادة الهاتف، ورمز الاقتران يحمي الاتصال.
- اتصال USB يستخدم ADB المصرّح به من الهاتف.
- المشروع مفتوح المصدر برخصة GPLv3.

</div>

---

## الدعم الحالي

يعمل صوت+ حاليًا على Linux x86_64 وأندرويد 5.0 فأحدث. ويندوز قادم لاحقًا. macOS وLinux ARM64 غير مدعومين حاليًا.

---

## أوامر الطرفية (اختيارية)

هذا القسم لمن يستخدم الطرفية فقط. من ثبّت التطبيق يمكنه تجاهله وفتح صوت+ من قائمة التطبيقات.

يثبّت المثبّت الأمر <span dir="ltr"><code>sawt</code></span> في <span dir="ltr"><code>~/.local/bin/sawt</code></span>. قد تحتاج إلى فتح طرفية جديدة أو تسجيل الخروج والدخول ليعمل <span dir="ltr"><code>sawt</code></span> في <span dir="ltr"><code>PATH</code></span>، أو استخدم المسار الكامل <span dir="ltr"><code>~/.local/bin/sawt</code></span>.

<div dir="rtl">

- <span dir="ltr"><code>sawt web</code></span>: يفتح الواجهة المحلية في المتصفح (ويشغّل الخدمة عند الحاجة).
- <span dir="ltr"><code>sawt status</code></span>: يعرض حالة البث والجهاز.
- <span dir="ltr"><code>sawt doctor</code></span>: يفحص متطلبات الحاسوب مثل PipeWire أو PulseAudio و<span dir="ltr"><code>adb</code></span> والمتصفح.
- <span dir="ltr"><code>sawt disconnect</code></span>: يوقف البث.
- <span dir="ltr"><code>sawt shutdown</code></span>: يوقف خدمة الحاسوب.
- <span dir="ltr"><code>sawt autostart on|off|status</code></span>: التشغيل مع الحاسوب: تفعيل أو إيقاف أو عرض الحالة، وهو متوقف افتراضيًا.
- <span dir="ltr"><code>sawt desktop install</code></span>: يثبّت مدخل صوت+ في قائمة التطبيقات.
- <span dir="ltr"><code>sawt help</code></span>: يعرض كل الأوامر.

</div>

للمزيد من التفاصيل: [دليل المستخدم المتقدّم](docs/advanced.ar.md).

---

<a id="devs"></a>

## للمطوّرين

هذا القسم مخصّص للمطوّرين فقط. بقية المستخدمين لا يحتاجون إليه.

### بناء خادم Rust من المصدر

```bash
cd daemon
cargo fmt --check
cargo clippy --offline --all-targets -- -D warnings
cargo test --offline
cargo build --release --offline
```

### حزمة لينكس الثابتة

يبني <span dir="ltr"><code>scripts/build-linux-static.sh</code></span> ملفًا تنفيذيًا ثابتًا بالكامل للينكس x86_64 (musl مع mbedTLS 3.6.8 ثابت). يحتاج إلى مصادر <span dir="ltr"><code>.toolchain/</code></span> المحلية المعتمدة مع SHA-256 مثبّت (mbedTLS 3.6.8 وrust-std 1.100.0 لهدف musl) وإلى <span dir="ltr"><code>musl-gcc</code></span> و<span dir="ltr"><code>cmake</code></span> مثبتين على النظام. ثم ينتج <span dir="ltr"><code>scripts/package-linux.sh</code></span> الحزمة <span dir="ltr"><code>dist/linux/sawt-plus-linux-x86_64.tar.gz</code></span>. لا يقوم السكربتان بأي تنزيل.

```bash
./scripts/build-linux-static.sh
./scripts/package-linux.sh
```

### بناء تطبيق أندرويد

استخدم <span dir="ltr"><code>source .toolchain/env.sh</code></span> أو اضبط <span dir="ltr"><code>JAVA_HOME</code></span> و<span dir="ltr"><code>ANDROID_HOME</code></span>، ثم:

```bash
./gradlew :app:assembleDebug
./gradlew :app:assembleRelease
scripts/check-android-ui.sh
python3 scripts/check-material3-web.py
```

إصدار release غير موقّع إلا إذا وُجد إعداد توقيع بمفتاح keystore؛ إصدار debug يستخدم مفتاح debug. سكربت <span dir="ltr"><code>scripts/setup-android.sh</code></span> ينزّل JDK 17 وAndroid SDK داخل <span dir="ltr"><code>.toolchain/</code></span> فقط بعد موافقتك إن كانت مفقودة.

### ملاحظات وترخيص

<div dir="rtl">

- تفاصيل إضافية في [ملاحظات خادم Rust](daemon/README.md).
- الترخيص: GPLv3، راجع [LICENSE](LICENSE).
- إشعارات الأطراف الثالثة في [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md): mbedTLS 3.6.8 برخصة Apache-2.0 OR GPL-2.0-or-later، ونص الترخيص في [docs/licenses/mbedTLS-LICENSE](docs/licenses/mbedTLS-LICENSE).
- الشكر للمشروع الأصلي [gdzx/audiosource](https://github.com/gdzx/audiosource) ولـ[sndcpy](https://github.com/rom1v/sndcpy) على النهج الأولي في تحويل الصوت.
- المستودع على [GitHub](https://github.com/apot4711-web/sawt-plus).

</div>
