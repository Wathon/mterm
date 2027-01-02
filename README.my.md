# mterm

[English](README.md)

မြန်မာစာကို မှန်မှန်ကန်ကန် ပြသပေးပြီး ကော်လံများကိုလည်း ညီညီညာညာ ဖြစ်စေသော terminal
အသေးလေး ဖြစ်ပါသည်။ သင် အမြဲသုံးနေကျ shell ကိုပဲ ဖွင့်ပေးပါသည်။ အတွင်းတွင် browser မပါပါ။

![မြန်မာဖိုင်အမည်များ၊ ကော်လံညီသော မြို့အမည်ဇယားနှင့် မြန်မာစာကြောင်းများ](pictures/burmese.png)

Tab များနှင့် pane များ ပါဝင်ပြီး shortcut များမှာ iTerm2 နှင့် တူပါသည်။ AI coding agent များနှင့်
script များ ဘာလုပ်နေသည်ကို tab ပေါ်တွင် မြင်နိုင်ပါသည်။

![pane သုံးခုနှင့် tab လေးခု ပါသော window။ tab များပေါ်တွင် working, waiting, done ဟု ပြထားသည်](pictures/panes.png)

## ထည့်သွင်းနည်း

64-bit Intel နှင့် AMD ကွန်ပျူတာများအတွက် ဖြစ်ပါသည်။

**Ubuntu 22.04၊ Debian 12 သို့မဟုတ် ထို့ထက်အသစ်**

```bash
sudo wget -O /etc/apt/sources.list.d/mterm.sources https://wathon.github.io/mterm/mterm.sources
sudo apt update
sudo apt install mterm
```

ထို့နောက် app menu ထဲတွင် mterm ကို တွေ့ပါမည်။ Version အသစ်များကို အခြား update များနှင့်အတူ
ရရှိပါမည်။

**Fedora**

```bash
sudo curl -o /etc/yum.repos.d/mterm.repo https://wathon.github.io/mterm/dnf/mterm.repo
sudo dnf install mterm
```

ပထမအကြိမ်တွင် dnf က key ကို လက်ခံမလား မေးပါမည်။ Key နံပါတ်မှာ `0xBE744DED` ဖြစ်ပါသည်။

**Zsh သုံးသူများ**

မြန်မာစာ မှန်ကန်စေရန် `~/.zshrc` ထဲတွင် `setopt COMBINING_CHARS` ဟူသော စာကြောင်းကို ထည့်ပါ။

**ပြန်ဖြုတ်ရန်**

```bash
sudo apt remove mterm
sudo rm /etc/apt/sources.list.d/mterm.sources
```

## အသုံးများသော ခလုတ်များ

| ခလုတ် | လုပ်ဆောင်ချက် |
|---|---|
| Ctrl+Shift+T | Tab အသစ် ဖွင့်ရန် |
| Ctrl+Shift+D | ညာဘက်တွင် pane အသစ် ဖွင့်ရန် |
| Win+Shift+D | အောက်ဘက်တွင် pane အသစ် ဖွင့်ရန် |
| Ctrl+Tab | နောက် tab သို့ သွားရန် |
| Ctrl+Shift+W | Pane ကို ပိတ်ရန် |
| Ctrl+Shift+N | Window အသစ် ဖွင့်ရန် |
| Ctrl+Shift+C | ရွေးထားသော စာကို copy ကူးရန် |
| Ctrl+Shift+V | Paste လုပ်ရန် |
| Right click | စာရွေးထားလျှင် copy ကူးပြီး မရွေးထားလျှင် paste လုပ်သည် |
| Ctrl + click | Link ကို browser တွင် ဖွင့်ရန် |
| Ctrl+Shift+F | စာရှာရန် |
| Ctrl++ / Ctrl+- | စာလုံးကြီးရန် / သေးရန် |
| Ctrl+Shift+/ | Shortcut အားလုံးကို mterm ထဲတွင် ကြည့်ရန် |
| Window အပေါ်ရှိ menu bar ကို နှိပ်ရန် | လုပ်ဆောင်ချက် အားလုံးကို ကြည့်ပြီး ရွေးရန် |

မြန်မာစာကို ရှာသည့်အခါ သရနှင့် အသတ်များကို မည်သည့်အစဉ်ဖြင့် ရိုက်ထားသည်ဖြစ်စေ ရှာတွေ့ပါသည်။

Ctrl ကို ဖိထားပြီး link ပေါ်သို့ mouse ကို ရွှေ့လျှင် ဖွင့်မည့် address အမှန်ကို အောက်ခြေတွင် ပြပါသည်။

## Agent က သင့်ကို လိုအပ်သည့်အခါ

Claude Code ကဲ့သို့ coding agent များ ဘာလုပ်နေသည်ကို tab ပေါ်တွင် ပြပါသည်။

| စကားလုံး | အရောင် | အဓိပ္ပာယ် |
|---|---|---|
| working | လိမ္မော် | အလုပ်လုပ်နေသည် |
| waiting | အပြာ | သင့်ခွင့်ပြုချက်၊ အဖြေ သို့မဟုတ် login ကို စောင့်နေသည် |
| done | အစိမ်း | ပြီးပြီ |
| error | အနီ | အမှားကြောင့် ရပ်သွားသည် |

သင် အခြား program ကို သုံးနေချိန်တွင် agent က သင့်ကို စောင့်နေလျှင် သို့မဟုတ် အလုပ်ပြီးသွားလျှင်
desktop notification ဖြင့် အသိပေးပါသည်။

## သိထားရန်

- ရှည်လျားသော မြန်မာစာလုံးသည် ညာဘက်အစွန်းတွင် အလယ်မှ ပြတ်သွားနိုင်ပါသည်။

အသေးစိတ်ကို [English README](README.md) တွင် ဖတ်နိုင်ပါသည်။ အမှားတွေ့လျှင် သို့မဟုတ် အကြံပေးလိုလျှင်
[Issues](https://github.com/Wathon/mterm/issues) တွင် မြန်မာလို ရေးနိုင်ပါသည်။
