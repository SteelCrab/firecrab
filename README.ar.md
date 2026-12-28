<div dir="rtl">

<p align="center">
  <a href="https://firecrab.dev/ar/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>نظام Linux صغير داخل جهازك</strong><br>
  اختر توزيعة Linux لتعمل فورًا. إذا حدث خلل، احذف البيئة المعزولة وأنشئ غيرها. يبقى جهازك كما هو.
</p>

<div dir="ltr">

<p align="center">
  <a href="https://github.com/SteelCrab/firecrab/releases/latest"><img alt="أحدث إصدار" src="https://img.shields.io/github/v/release/SteelCrab/firecrab?color=e5432d"></a>
  <img alt="الأنظمة المدعومة" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-22211d">
  <a href="LICENSE"><img alt="الترخيص" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
  <a href="https://codecov.io/gh/SteelCrab/firecrab"><img alt="Codecov" src="https://codecov.io/gh/SteelCrab/firecrab/branch/main/graph/badge.svg"></a>
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="README.ko.md">한국어</a> ·
  <a href="README.ja.md">日本語</a> ·
  <a href="README.zh.md">简体中文</a> ·
  <a href="README.zh-Hant.md">繁體中文</a> ·
  <a href="README.es.md">Español</a> ·
  <a href="README.fr.md">Français</a> ·
  <a href="README.de.md">Deutsch</a> ·
  <a href="README.it.md">Italiano</a><br>
  <a href="README.pt-BR.md">Português</a> ·
  <a href="README.ru.md">Русский</a> ·
  <a href="README.pl.md">Polski</a> ·
  <a href="README.tr.md">Türkçe</a> ·
  <a href="README.ar.md">العربية</a> ·
  <a href="README.hi.md">हिन्दी</a> ·
  <a href="README.id.md">Bahasa Indonesia</a> ·
  <a href="README.vi.md">Tiếng Việt</a> ·
  <a href="README.th.md">ไทย</a>
</p>

</div>

<p align="center">
  <a href="https://firecrab.dev/ar/"><img src="assets/readme/firecrab.en.gif" width="880" alt="اختيار توزيعة Linux وفتح الطرفية وتشغيل التطبيقات والحاويات وإسناد مهمة إلى وكيل ذكاء اصطناعي داخل البيئة المعزولة"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/ar/">الموقع</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">تنزيل</a> ·
  <a href="https://firecrab.dev/en/docs/">الوثائق (بالإنجليزية)</a> ·
  <a href="CHANGELOG.md">سجل التغييرات</a>
</p>

## ما الذي يتيحه لك Firecrab؟

- **ما عليك سوى الاختيار.** يحدّد Firecrab الاسم وإعدادات المعالج والذاكرة تلقائيًا. اكتب بضعة أحرف لتظهر الصور المطابقة مع أيقوناتها.
- **نظام Linux حقيقي.** كل بيئة معزولة هي جهاز كمبيوتر صغير له نواة خاصة به. إذا تعطّلت إحدى البيئات، تواصل البيئات الأخرى عملها.
- **يمكنك التعديل لاحقًا.** غيّر اسم البيئة المعزولة وإعدادات المعالج والذاكرة والقرص والشبكات والمنافذ. يمكنك أيضًا اختيار أيقونة لها.
- **التجربة نفسها على Mac وWindows وLinux.** التطبيق نفسه والأوامر نفسها ونظام Linux نفسه. لا يزال تطبيقا Windows وLinux في مرحلة المعاينة.
- **تطبيقات Linux في نوافذ عادية.** انقر على تطبيق داخل البيئة المعزولة ليفتح في نافذة على شاشتك.
- **الطرفيات داخل التطبيق.** افتح بيئة معزولة في تبويب. لا تحتاج إلى تطبيق طرفية آخر.
- **تشغيل الحاويات بنقرة واحدة.** يمكنك استخدام صور Docker Hub كما هي. بعد تشغيل الحاوية، افتح عنوانها على localhost.
- **الذكاء الاصطناعي يعمل داخل البيئة المعزولة.** سجّل الدخول إلى حسابك لدى <span dir="ltr">Codex</span> أو <span dir="ltr">Claude</span> أو <span dir="ltr">Cursor</span> أو <span dir="ltr">GitHub Copilot</span> أو مزوّد آخر. اختر نموذجًا في المحادثة. يمكنك استخدام البيئة المعزولة نفسها أثناء عمل الوكيل. أنت من يحدّد ما يُسمح للوكيل بفعله.
- **مفاتيح <span dir="ltr">SSH</span>.** أنشئ مفتاحًا في التطبيق [للاتصال ببيئة معزولة](public-docs/guides/ssh-keys.md) أو للاتصال بـ <span dir="ltr">GitHub</span> من داخلها.
- **التحديثات داخل التطبيق.** يُعلمك <span dir="ltr">Firecrab</span> بصدور نسخة جديدة ويثبّتها عندما تختار «تحديث». ويعرض كل ميزة جديدة في فيديو قصير.
- **ملفاتك تبقى خارج البيئة المعزولة.** لا يمكن للبيئة المعزولة الاطّلاع على صورك أو مستنداتك أو كلمات السر. حتى لو حذفت البيئة، يبقى كل شيء في مكانه.
- **نافذة أو طرفية أو متصفح.** يمكنك الوصول إلى البيئات المعزولة نفسها من الواجهة التي تناسبك. عند الاتصال بخادم عبر SSH، استخدم واجهة الطرفية.
- **شاهد كيف تتصل الأجزاء ببعضها.** توضّح الرسوم المتحركة في التطبيق كيف ترتبط الشبكات بمساحات التخزين.

يمكنك أيضًا إدارة المهام المجدولة والشبكات ووحدات التخزين. لكل أمر فيديو قصير يشرح طريقة استخدامه. يتوفر التطبيق بـ18 لغة.

## تنزيل

| الجهاز | المتطلبات | الملف |
| --- | --- | --- |
| **Mac** | معالج Apple M3 أو أحدث، ونظام macOS 15 أو أحدث | [<span dir="ltr">`.dmg`</span>](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux (معاينة)** | x86_64 أو arm64 مع إمكانية الوصول إلى <span dir="ltr">`/dev/kvm`</span>. يلزم Debian 12 أو Ubuntu 24.04 أو Fedora 40 أو إصدار أحدث | [<span dir="ltr">`.deb`</span> أو <span dir="ltr">`.rpm`</span>](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows (معاينة)** | معالج Intel أو <span dir="ltr">AMD (x64)</span>، وWSL2، ودعم المحاكاة الافتراضية على مستوى العتاد | [<span dir="ltr">`.msi`</span>](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

يتحقق التطبيق عند تشغيله لأول مرة من أن جهازك يستوفي المتطلبات. استخدم [<span dir="ltr">`SHA256SUMS`</span>](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS) للتحقق من الملف الذي نزّلته.

> [!NOTE]
> لم تتحقق Apple من هذا الإصدار بعد، لذا يمنع macOS فتحه في المرة الأولى. حاول فتح Firecrab مرة واحدة. ثم انتقل إلى **إعدادات النظام** > **الخصوصية والأمن** واختر **فتح على أية حال**.

## بيئتك المعزولة الأولى

البيئة المعزولة هي جهاز كمبيوتر صغير يعمل بنظام Linux داخل جهازك.

1. افتح **Firecrab** واختر **بدء الإعداد**.
2. انقر على <kbd>+</kbd> بجانب **البيئات المعزولة**، ثم اختر توزيعة Linux.
3. اختر **إنشاء وتشغيل**.
4. اختر **فتح طرفية**. أنت الآن داخل Linux.

يشرح دليل [الخطوات الأولى](https://firecrab.dev/en/docs/start) كل خطوة بالتفصيل. ويوضّح أيضًا طريقة استخدام تطبيقات Linux والحاويات والذكاء الاصطناعي.

## من الطرفية

على جهاز Mac، يكفي أمر واحد لفتح shell في Ubuntu. عند تشغيل الأمر لأول مرة، ينشئ Firecrab البيئة المعزولة لك.

<div dir="ltr">

```sh
firecrab shell
```

</div>

كل ما تكتبه بعد <span dir="ltr">`--`</span> يُنفّذ كأمر واحد داخل البيئة المعزولة.

<div dir="ltr">

```sh
firecrab shell -- uname -a
```

</div>

راجع [دليل shell](public-docs/guides/shell.md) و[قائمة الأوامر الكاملة](public-docs/reference/cli.md).

## على خادم Linux

يعمل الأمر والخدمة من دون التطبيق. ولا يُعدّ أيّ منهما إصدار معاينة. يحتاج الخادم إلى systemd وإمكانية الوصول إلى <span dir="ltr">`/dev/kvm`</span>. شغّل برنامج التثبيت بحساب المستخدم العادي، من دون <span dir="ltr">`sudo`</span>.

<div dir="ltr">

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

</div>

بعد ذلك، افتح لوحة التحكم على العنوان <span dir="ltr">`http://127.0.0.1:5523/`</span>. يمكنك من هناك إنشاء أجهزة microVM وشبكات وصور، وكذلك [نشر صور الحاويات كخدمات](public-docs/guides/microservices.md). لتثبيت إصدار جديد، نفّذ الأمر <span dir="ltr">`sudo firecrab update --apply`</span>.

للمزيد، راجع أدلة [التثبيت](public-docs/getting-started/installation.md) و[لوحة التحكم](public-docs/guides/dashboard.md) و[التشغيل](public-docs/guides/operations.md) و[واجهة REST API](public-docs/reference/api.md).

## كيف يعمل Firecrab؟

كل بيئة معزولة هي جهاز افتراضي مصغّر (microVM) يعمل بتقنية [Firecracker](https://firecracker-microvm.github.io/) وله نواة وقرص خاصان به. على Linux، يستخدم Firecrab تقنية KVM مباشرةً. وعلى macOS وWindows، يدير نظام Debian صغيرًا ويشغّل البيئات المعزولة داخله.

![يعمل Firecrab مباشرةً على Linux، أما على macOS وWindows فيعمل داخل نظام Debian يديره بنفسه.](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>شعارات Linux وApple وDebian من <span dir="ltr">simple-icons (CC0)</span>، وأيقونة الترس من <span dir="ltr">Lucide (ISC)</span>. جميع الشعارات والعلامات التجارية مملوكة لأصحابها.</sub>

ستجد التفاصيل في [دليل البنية](public-docs/reference/architecture.md).

## القيود المعروفة

- لا يزال تطبيقا Linux وWindows في مرحلة المعاينة. لم نختبر تطبيق Windows أو نافذة Linux على أجهزة فعلية في هذا الإصدار.
- لا يمكنك حتى الآن مشاركة مجلد بين جهازك والبيئة المعزولة.
- يفتح كل تطبيق Linux في نافذة مستقلة. لا يمكن فتح التطبيقات التي تتطلب X11.
- لا يمكن تشغيل وكلاء <span dir="ltr">Antigravity</span> و<span dir="ltr">Cursor</span> و<span dir="ltr">Kimi</span> على نظام <span dir="ltr">Alpine</span>.
- بعض وكلاء الذكاء الاصطناعي يقرؤون الملفات أو ينفّذون الأوامر دون طلب إذن. يضع التطبيق نقطة بجانب هذه الإجراءات في قسم «الأذونات».
- يعمل الأمر <span dir="ltr">`firecrab shell`</span> على macOS فقط، ولا ينشئ إلا بيئات معزولة بنظام Ubuntu.

[عرض جميع القيود المعروفة](https://firecrab.dev/en/docs/known-limits)

## الوثائق (بالإنجليزية)

| | |
| --- | --- |
| [الخطوات الأولى](https://firecrab.dev/en/docs/start) | من التثبيت إلى فتح أول طرفية |
| [الأوامر](https://firecrab.dev/en/docs/commands) | الأوامر الشائعة ومقاطع تشرح استخدامها |
| [داخل البيئة المعزولة](https://firecrab.dev/en/docs/sandbox) | البيئات المعزولة والنوى والشبكات والتخزين |
| [الذكاء الاصطناعي وحدوده](https://firecrab.dev/en/docs/ai) | ما يُسمح للوكيل بفعله داخل البيئة المعزولة |
| [أدلة الخادم وواجهة API](public-docs/README.md) | التثبيت والتشغيل واستكشاف الأخطاء وإصلاحها (بالإنجليزية) |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | أسئلة عن الشفرة المصدرية |

## المساهمة

نرحّب ببلاغات الأخطاء والمساهمات في الوثائق والشفرة. يشرح ملف [CONTRIBUTING.md](CONTRIBUTING.md) كيفية تشغيل Firecrab من الشفرة المصدرية واختبار التغييرات.

Firecrab برنامج مجاني ومفتوح المصدر، متاح بموجب ترخيص [Apache License 2.0](LICENSE).

</div>
