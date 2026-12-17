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
    <img alt="ويندوز x86_64 (مرشّح الإصدار، بانتظار التحقق)" src="https://img.shields.io/badge/Windows-x86__64%20RC-0078d4?style=for-the-badge&logo=windows&logoColor=white">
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

صوت+ يحوّل هاتف أندرويد إلى لاقط صوت لحاسوب لينكس أو ويندوز: يلتقط الصوت من الهاتف ويرسله عبر شبكة Wi-Fi المحلية أو كابل USB، فيظهر على الحاسوب كمصدر صوت باسم **Sawt+** (<span dir="ltr"><code>sawt-plus</code></span>) على لينكس أو عبر **CABLE Output** على ويندوز، تختاره في أي تطبيق اجتماعات أو تسجيل. لينكس x86_64 مُختبَر ومدعوم. ويندوز x86_64 مشمول في مرشّح الإصدار هذا وينتظر تحقق المالك على ويندوز حقيقي أو جهاز افتراضي قبل الإصدار؛ لم يُختبر على ويندوز حقيقي بعد.

**ما تحتاجه:** هاتف أندرويد 5.0 أو أحدث وحاسوب لينكس أو ويندوز x86_64 مع متصفح ويب. على لينكس يحتاج الحاسوب إلى PipeWire أو PulseAudio. على ويندوز يحتاج إخراج الصوت إلى **VB-CABLE** (برنامج تبرّعات من VB-Audio)، وتحتاج **Android Platform-Tools** (<span dir="ltr"><code>adb</code></span>) إلى كابل USB فقط. يعمل Wi-Fi بلا <span dir="ltr"><code>adb</code></span> وبلا اتصال إنترنت؛ تنزيل المتطلبات الاختياري من المثبّت لا يستخدم الإنترنت إلا إذا أكملت صفحة المتطلبات مع إبقاء الخيارات التي تريدها محددة. ثم تحتاج إما شبكة Wi-Fi محلية مشتركة بين الهاتف والحاسوب (بلا حاجة إلى كابل أو <span dir="ltr"><code>adb</code></span>) أو كابل USB مع تمكين «تصحيح USB» وتثبيت <span dir="ltr"><code>adb</code></span> (بلا حاجة إلى شبكة مشتركة). على ويندوز لا يوجد إخراج صوت بدون VB-CABLE (يعرض صوت+ رسالة واضحة ولا ينهار، ويبقى الاقتران وWi-Fi يعملان). لا يحتاج صوت+ إلى root ولا إلى حساب ولا إلى إنترنت لنقل الصوت.

---

<a id="start"></a>

## التثبيت وأول استخدام

### ثبّت تطبيق الهاتف

نزّل [ملف التطبيق المباشر](https://github.com/apot4711-web/sawt-plus/releases/latest/download/sawt-plus.apk) (الاسم <span dir="ltr"><code>sawt-plus.apk</code></span>) ثم افتح الملف على الهاتف. اسمح للمتصفح أو مدير الملفات بالتثبيت من هذا المصدر، واختر **تثبيت على أي حال** إذا ظهر تحذير. بعد التثبيت افتح تطبيق **صوت+**.

### ثبّت برنامج الحاسوب (ويندوز — مرشّح الإصدار)

دعم ويندوز x86_64 مشمول في مرشّح الإصدار هذا على الفرع <span dir="ltr"><code>windows-rust</code></span>. **لم يُختبر بعد** على ويندوز حقيقي أو جهاز افتراضي؛ سيتحقق منه المالك على ويندوز حقيقي أو جهاز افتراضي قبل الإصدار. ستُرفق ملفات ويندوز <span dir="ltr"><code>sawt-plus-windows-x86_64-setup.exe</code></span> و<span dir="ltr"><code>sawt-plus-windows-x86_64-portable.zip</code></span> بالإصدار بعد هذا التحقق. المثبّت غير موقّع رقميًا، لذلك قد يظهر تحذير SmartScreen «ناشر غير معروف»: اختر **معلومات إضافية ← تشغيل على أي حال**. لا يحمل أي ملف من ملفات صوت+ توقيع Authenticode.

<div dir="rtl">

1. شغّل <span dir="ltr"><code>sawt-plus-windows-x86_64-setup.exe</code></span> (بلا حاجة إلى الطرفية). يثبّت صوت+ للمستخدم الحالي في <span dir="ltr"><code>%LOCALAPPDATA%\Programs\SawtPlus</code></span> **بلا صلاحيات مسؤول**، ويضيف اختصار **Sawt+ (صوت+)** في قائمة ابدأ (يشغّل <span dir="ltr"><code>sawt-launch.exe</code></span> ويفتح الواجهة، ويشغّل الخدمة عند الحاجة)، ولا يفعّل التشغيل التلقائي. لا يوجد اختصار على سطح المكتب في ويندوز.
2. في صفحة **المتطلبات** يمكنك اختياريًا تنزيل المتطلبات من المصادر الرسمية (الخياران محددان افتراضيًا عند غيابهما ويمكنك إلغاؤهما؛ لا يبدأ أي تنزيل إلا بعد الضغط على «التالي»، ولأدوات USB يجب وضع علامة الموافقة على اتفاقية Android SDK قبل التنزيل): **Platform-Tools** من Google (مطلوبة لـ USB فقط؛ تصحيح USB يمنح صلاحيات واسعة) أو **VB-CABLE** من VB-Audio (مطلوبة لإخراج الصوت؛ برنامج تبرّعات وصوت+ غير تابع لـ VB-Audio). التنزيل يتصل بخوادمي Google وVB-Audio ويكشف عنوان IP لجهازك لهما. لا يجمع صوت+ هذه الملفات ولا يعيد توزيعها. مثبّت VB-CABLE نفسه يعرض طلب صلاحيات المسؤول (UAC) المرئي، ولا يرفع صوت+ الصلاحيات بصمت؛ قد يطلب ويندوز إعادة تشغيل بعد تثبيته.
3. إن فشل تنزيل تعرض صفحة الفشل السبب وتوفّر **التثبيت اليدوي** (رابط الصفحة الرسمية) و**فحص وإكمال** (إعادة المحاولة للمتطلبات الناقصة فقط) و**متابعة التثبيت** (تثبيت صوت+ رغم ذلك). الروابط والخطوات اليدوية موجودة أيضًا في قسم متطلبات ويندوز بالأسفل.
4. البديل المحمول <span dir="ltr"><code>sawt-plus-windows-x86_64-portable.zip</code></span> لا يحتاج إلى مثبّت: فك ضغطه وشغّل <span dir="ltr"><code>sawt-launch.exe</code></span> أو <span dir="ltr"><code>sawt.exe</code></span> من مجلده. يحتوي على <span dir="ltr"><code>SHA256SUMS</code></span> داخلي للتحقق.

</div>

الإعدادات والسجلات ورمز الوصول والقفل موجودة في <span dir="ltr"><code>%LOCALAPPDATA%\sawt-plus</code></span> على ويندوز. تسأل إزالة التثبيت هل تريد الاحتفاظ بالإعدادات والاقترانات أو حذفها.

### ثبّت برنامج الحاسوب (لينكس)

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

على لينكس افتح **صوت+** (Sawt+) من قائمة التطبيقات، وعلى ويندوز افتح **Sawt+ (صوت+)** من قائمة ابدأ. أول فتح يشغّل خدمة الحاسوب ويفتح الصفحة المحلية في المتصفح. لا تحتاج إلى الطرفية بعد التثبيت.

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

### متطلبات ويندوز (بلا أوامر مدير حزم)

<div dir="rtl">

- **VB-CABLE** من VB-Audio مطلوب لأي إخراج صوت: يكتب صوت+ إلى **CABLE Input**، وتسجّل تطبيقات الاجتماعات أو تختار **CABLE Output**. البرنامج تبرّعات والتبرع اختياري عبر <https://shop.vb-audio.com/en/win-apps/11-vb-cable.html>. صوت+ غير تابع لـ VB-Audio. الصفحة الرسمية: <https://vb-audio.com/Cable/>. نزّل مثبّته وشغّله بصلاحيات المسؤول، ثم **أعد تشغيل ويندوز** إن طُلب ذلك لتظهر CABLE Input وCABLE Output. بدون VB-CABLE لا يوجد إخراج صوت؛ يعرض صوت+ رسالة واضحة ولا ينهار، ويبقى الاقتران وWi-Fi يعملان.
- **USB فقط — Android Platform-Tools (<span dir="ltr"><code>adb</code></span>):** الصفحة الرسمية <https://developer.android.com/tools/releases/platform-tools>، وملف Windows الثابت <https://dl.google.com/android/repository/platform-tools-latest-windows.zip> (وفق [اتفاقية Android SDK](https://developer.android.com/studio/terms)). فك ضغطه وضعه في <span dir="ltr"><code>PATH</code></span> أو انسخ <span dir="ltr"><code>adb.exe</code></span> و<span dir="ltr"><code>AdbWinApi.dll</code></span> و<span dir="ltr"><code>AdbWinUsbApi.dll</code></span> إلى <span dir="ltr"><code>%LOCALAPPDATA%\Programs\SawtPlus</code></span>. فعّل «تصحيح USB» على الهاتف ووافق على طلب الحاسوب. غياب <span dir="ltr"><code>adb</code></span> أو عدم تصريح الهاتف أو إطفاء «تصحيح USB» يعرض رسائل عربية واضحة؛ وتعمل نوافذ adb مخفية.
- **Wi-Fi فقط** لا يحتاج <span dir="ltr"><code>adb</code></span> ولا اتصال إنترنت. جدار حماية ويندوز والمنفذ 8765: اسمح لـ**Sawt+** أو لمنفذ TCP رقم 8765 يدويًا من إعدادات جدار الحماية (لا يعدّل صوت+ قواعد الجدار تلقائيًا). إذا مُنع الاكتشاف فاستخدم <span dir="ltr"><code>sawt.exe pair IP:8765 CODE</code></span> من الطرفية كبديل.
- لا ينزّل المثبّت Platform-Tools أو VB-CABLE إلا بعد موافقة صريحة ومن المصادر الرسمية؛ هذا يكشف عنوان IP لجهازك لخوادمي Google وVB-Audio ولا يعيد توزيع ملفاتهما.

</div>

### متطلبات لينكس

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

- افتح الصفحة المحلية في المتصفح، أو استخدم مدخل **صوت+** من قائمة التطبيقات على لينكس أو اختصار **Sawt+ (صوت+)** من قائمة ابدأ على ويندوز لفتحها.
- من الصفحة اختر الهاتف إن لزم، وتحقّق من الاتصال، واضبط مستوى الصوت، واكتم لاقط الصوت، أو اقطع الاتصال.
- في تطبيق الاجتماعات أو التسجيل (مثل Zoom أو Meet أو أي تطبيق آخر) اختر مصدر الصوت **Sawt+** (<span dir="ltr"><code>sawt-plus</code></span>) على لينكس، أو **CABLE Output** على ويندوز، كلاقط صوت.
- اضبط مستوى الصوت في مكان واحد فقط (الهاتف أو الحاسوب)، لأن المستويين يتضاعفان. ويمكنك الكتم من الواجهة.
- إغلاق صفحة المتصفح لا يوقف الخدمة ولا يُفتح أي متصفح عند تسجيل الدخول. لإيقاف الخدمة استخدم زر الإيقاف في الواجهة (زر الطاقة) أو أوقفها من تطبيق الهاتف.
- خيار **التشغيل مع الحاسوب** في الإعدادات متوقف افتراضيًا، ويمكنك تفعيله إن أردت. على ويندوز هو قيمة Run اختيارية للمستخدم في السجل باسم <span dir="ltr"><code>Sawt+</code></span> (<span dir="ltr"><code>HKCU\Software\Microsoft\Windows\CurrentVersion\Run</code></span>) تشغّل <span dir="ltr"><code>"sawt-launch.exe" autostart</code></span>، بلا خدمة مسؤول وبلا متصفح عند تسجيل الدخول.

</div>

---

<a id="problems"></a>

## مشاكل شائعة

<!-- ملاحظة: ترتيب الأعمدة معكوس في المصدر عمدًا ليظهر عمود المشكلة على اليمين عند العرض من اليمين إلى اليسار. -->

| ما يمكنك تجربته | المشكلة |
| --- | --- |
| تأكد أن الهاتف والحاسوب على شبكة Wi-Fi المحلية نفسها، واسمح للمنفذ <span dir="ltr"><code>8765</code></span> في جدار الحماية، ثم اضغط **بحث في الشبكة** أو أعد فتح الصفحة. على ويندوز اسمح لـSawt+ أو لمنفذ TCP رقم 8765 يدويًا في جدار الحماية، أو جرّب <span dir="ltr"><code>sawt.exe pair IP:8765 CODE</code></span>. | لا يظهر الهاتف في الصفحة |
| تأكد أن PipeWire أو PulseAudio يعمل، واختر **Sawt+** كمصدر افتراضي من إعدادات الصوت في النظام. | لا يظهر مصدر <span dir="ltr"><code>sawt-plus</code></span> (لينكس) |
| ثبّت VB-CABLE من VB-Audio، وأعد تشغيل ويندوز إن طُلب بعد التثبيت، واختر **CABLE Output** في تطبيق الاجتماعات أو التسجيل؛ راجع قسم متطلبات ويندوز. | لا يوجد صوت أو لا يظهر VB-CABLE أو CABLE Input (ويندوز) |
| اضغط **رمز جديد** في تطبيق الهاتف وأدخل الرمز الجديد. | رُفض رمز الاقتران أو انتهت صلاحيته |
| قرّب الهاتف من الراوتر، أو استخدم شبكة 5 GHz إن أمكن، أو استخدم كابل USB. | الصوت متقطع |
| فعّل تصحيح USB واسمح للحاسوب على الهاتف، وتحقق من <span dir="ltr"><code>adb devices</code></span>. على ويندوز إن كان adb مفقودًا أو غير مصرّح أو تصحيح USB مطفأً يعرض صوت+ رسالة عربية واضحة؛ وتعمل نوافذ adb مخفية. | الهاتف لا يظهر عبر USB |
| افتح صوت+ من قائمة التطبيقات/قائمة ابدأ، أو شغّل <span dir="ltr"><code>sawt web</code></span> (على ويندوز <span dir="ltr"><code>sawt.exe web</code></span>) من الطرفية. | الصفحة تطلب رمز الوصول المحلي |
| أضف <span dir="ltr"><code>~/.local/bin</code></span> إلى <span dir="ltr"><code>PATH</code></span> أو استخدم <span dir="ltr"><code>~/.local/bin/sawt</code></span>. | تظهر <span dir="ltr"><code>sawt: command not found</code></span> (لمن يستخدم الطرفية) |
| ملفات ويندوز والمثبّت غير موقّعة؛ اختر **معلومات إضافية ← تشغيل على أي حال**. | يظهر تحذير SmartScreen «ناشر غير معروف» (ويندوز) |
| <span dir="ltr"><code>%LOCALAPPDATA%\sawt-plus</code></span> (<span dir="ltr"><code>config.toml</code></span> و<span dir="ltr"><code>api.token</code></span> و<span dir="ltr"><code>daemon.log</code></span> و<span dir="ltr"><code>daemon.lock</code></span>). | أين إعدادات وسجلات ويندوز؟ |

تفاصيل أكثر في [دليل المستخدم المتقدّم](docs/advanced.ar.md).

---

<a id="privacy"></a>

## الخصوصية والأمان

<div dir="rtl">

- لا حساب ولا سحابة ولا حاجة إلى إنترنت لنقل الصوت.
- يبقى الصوت على شبكتك المحلية أو على كابل USB.
- اتصال Wi-Fi مشفّر باستخدام TLS مع تثبيت شهادة الهاتف، ورمز الاقتران يحمي الاتصال.
- اتصال USB يستخدم ADB المصرّح به من الهاتف.
- مثبّت ويندوز لا ينزّل Platform-Tools أو VB-CABLE إلا بعد موافقة صريحة من المصادر الرسمية لـGoogle وVB-Audio (مع كشف عنوان IP لجهازك لهما)، ولا يجمع ملفاتهما ولا يعيد توزيعها؛ وVB-CABLE برنامج تبرّعات من VB-Audio وصوت+ غير تابع له.
- المشروع مفتوح المصدر برخصة GPLv3.

</div>

---

## الدعم الحالي

يعمل صوت+ على **Linux x86_64** وأندرويد 5.0 فأحدث. **ويندوز x86_64** مشمول في مرشّح الإصدار هذا وينتظر تحقق المالك على ويندوز حقيقي أو جهاز افتراضي قبل الإصدار؛ لم يُختبر على ويندوز حقيقي بعد. لا يُبنى ويندوز ARM64 وهو غير مدعوم حاليًا. macOS وLinux ARM64 غير مدعومين.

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

**أوامر طرفية على ويندوز (اختيارية):** شغّل <span dir="ltr"><code>sawt.exe</code></span> من مجلد التثبيت (<span dir="ltr"><code>%LOCALAPPDATA%\Programs\SawtPlus</code></span>) أو من مجلد النسخة المحمولة المستخرج. الإعدادات والسجلات في <span dir="ltr"><code>%LOCALAPPDATA%\sawt-plus</code></span> (<span dir="ltr"><code>config.toml</code></span> و<span dir="ltr"><code>api.token</code></span> و<span dir="ltr"><code>daemon.log</code></span> و<span dir="ltr"><code>daemon.lock</code></span>).

<div dir="rtl">

- <span dir="ltr"><code>sawt.exe web</code></span>: يفتح الواجهة المحلية (ويشغّل الخدمة عند الحاجة).
- <span dir="ltr"><code>sawt.exe status</code></span>: يعرض حالة البث والجهاز.
- <span dir="ltr"><code>sawt.exe doctor</code></span>: يفحص متطلبات ويندوز (VB-CABLE وPlatform-Tools/adb وجدار الحماية والتشغيل التلقائي والخادم).
- <span dir="ltr"><code>sawt.exe disconnect</code></span>: يوقف البث.
- <span dir="ltr"><code>sawt.exe shutdown</code></span>: يوقف خدمة الحاسوب.
- <span dir="ltr"><code>sawt.exe autostart on|off|status</code></span>: التشغيل مع ويندوز الاختياري عبر قيمة HKCU Run باسم <span dir="ltr"><code>Sawt+</code></span>؛ متوقف افتراضيًا.
- <span dir="ltr"><code>sawt.exe pair IP:8765 CODE</code></span>: بديل يدوي لاقتران Wi-Fi.
- <span dir="ltr"><code>sawt.exe help</code></span>: يعرض كل الأوامر.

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

### بناء ويندوز المتقاطع (من لينكس)

يبني <span dir="ltr"><code>scripts/build-windows.sh</code></span> ملفي ويندوز x86_64 التنفيذيين (<span dir="ltr"><code>sawt.exe</code></span> و<span dir="ltr"><code>sawt-launch.exe</code></span>)، وينتج <span dir="ltr"><code>scripts/package-windows.sh</code></span> الملفات <span dir="ltr"><code>dist/windows/sawt-plus-windows-x86_64-setup.exe</code></span> و<span dir="ltr"><code>dist/windows/sawt-plus-windows-x86_64-portable.zip</code></span> و<span dir="ltr"><code>dist/windows/SHA256SUMS</code></span>. لا يقوم أي من السكربتين بأي تنزيل. على فيدورا يحتاج إلى حزم النظام <span dir="ltr"><code>mingw64-gcc</code></span> و<span dir="ltr"><code>mingw32-nsis</code></span> و<span dir="ltr"><code>rust-std-static-x86_64-pc-windows-gnu</code></span> و<span dir="ltr"><code>cmake</code></span> و<span dir="ltr"><code>make</code></span>، وإلى مصدر mbedTLS 3.6.8 المحلي المعتمد <span dir="ltr"><code>.toolchain/src/mbedtls-3.6.8.tar.bz2</code></span> (SHA-256 <span dir="ltr"><code>bc54b818e87f49c0b3281dd85d24adaede0e63b4e822e3fbd49c005a38b9595b</code></span>، مستخرجًا في <span dir="ltr"><code>.toolchain/src/mbedtls-3.6.8</code></span>). يبني السكربتان mbedTLS الثابت لـmingw ويشغّلان <span dir="ltr"><code>cargo --offline --release --target x86_64-pc-windows-gnu</code></span>.

```bash
./scripts/build-windows.sh
./scripts/package-windows.sh
```

حالة التحقق: اختبارات لينكس وفحوصها وفحص Wine جزئي فقط. التحقق على ويندوز حقيقي أو جهاز افتراضي ما زال منتظرًا (صفحات المثبّت المخصّصة، وصوت WASAPI/VB-CABLE، وUAC، وجدار الحماية، وتغيّر الأجهزة، وإعادة تشغيل الخدمة، إلخ)؛ ويندوز مشمول في مرشّح الإصدار هذا وينتظر تحقق المالك قبل الإصدار. ينجح فاحص الويب 58/58، ويعرض <span dir="ltr"><code>cargo test --offline</code></span> 221 اختبارًا ناجحًا و8 متجاهلة.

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
- إشعارات الأطراف الثالثة في [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md): mbedTLS 3.6.8 برخصة Apache-2.0 OR GPL-2.0-or-later (لبنائي لينكس وويندوز)، ونص الترخيص في [docs/licenses/mbedTLS-LICENSE](docs/licenses/mbedTLS-LICENSE)؛ وترخيص وقت تشغيل مثبّت NSIS في [docs/licenses/NSIS-LICENSE.txt](docs/licenses/NSIS-LICENSE.txt).
- الشكر للمشروع الأصلي [gdzx/audiosource](https://github.com/gdzx/audiosource) ولـ[sndcpy](https://github.com/rom1v/sndcpy) على النهج الأولي في تحويل الصوت.
- المستودع على [GitHub](https://github.com/apot4711-web/sawt-plus).

</div>
