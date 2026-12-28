<p align="center">
  <a href="https://firecrab.dev/pl/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>Mały Linux na twoim komputerze</strong><br>
  Wybierz dystrybucję Linuksa, a Firecrab od razu ją uruchomi. Jeśli coś pójdzie nie tak, usuń piaskownicę i utwórz nową. Na twoim komputerze nic się nie zmieni.
</p>

<p align="center">
  <a href="https://github.com/SteelCrab/firecrab/releases/latest"><img alt="Najnowsze wydanie" src="https://img.shields.io/github/v/release/SteelCrab/firecrab?color=e5432d"></a>
  <img alt="Platformy" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-22211d">
  <a href="LICENSE"><img alt="Licencja" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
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

<p align="center">
  <a href="https://firecrab.dev/pl/"><img src="assets/readme/firecrab.en.gif" width="880" alt="Wybierz dystrybucję Linuksa, otwórz terminal, uruchom aplikacje i kontenery, a potem zleć zadanie agentowi AI w piaskownicy"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/pl/">Strona główna</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">Pobierz</a> ·
  <a href="https://firecrab.dev/en/docs/">Dokumentacja (po angielsku)</a> ·
  <a href="CHANGELOG.md">Historia zmian</a>
</p>

## Co potrafi Firecrab

- **Wystarczy wybrać.** Firecrab dobierze nazwę, liczbę procesorów i ilość pamięci. Wpisz kilka liter, a zobaczysz pasujące obrazy wraz z ikonami.
- **Prawdziwy Linux.** Każda piaskownica to mały komputer z własnym jądrem. Gdy jedna przestanie działać, pozostałe pracują dalej.
- **Zmiany możesz wprowadzić później.** Zmień nazwę piaskownicy, liczbę procesorów, ilość pamięci, rozmiar dysku, sieci i porty. Możesz też wybrać ikonę.
- **Tak samo na Macu, w Windows i w Linuksie.** Ta sama aplikacja, te same polecenia i ten sam Linux. Aplikacje dla systemów Windows i Linux są jeszcze w wersji zapoznawczej.
- **Aplikacje dla systemu Linux w zwykłych oknach.** Kliknij aplikację w piaskownicy, a otworzy się w osobnym oknie na ekranie.
- **Terminale w aplikacji.** Otwórz piaskownicę w karcie. Nie potrzebujesz osobnej aplikacji terminala.
- **Kontenery jednym kliknięciem.** Obrazy z Docker Hub działają bez zmian. Po uruchomieniu kontenera otwórz jego adres na localhost.
- **AI pracuje w piaskownicy.** Wybierz dostawcę, np. Codex, Claude, Cursor lub GitHub Copilot. Zaloguj się i wybierz model na czacie. Gdy agent pracuje, możesz korzystać z tej samej piaskownicy. Ty decydujesz, co agent może robić.
- **Klucze SSH.** Utwórz w aplikacji klucz do [połączenia z piaskownicą](public-docs/guides/ssh-keys.md) lub do połączenia piaskownicy z GitHubem.
- **Aktualizacje w aplikacji.** Firecrab powiadomi cię o nowej wersji i zainstaluje ją, gdy wybierzesz „Zaktualizuj”. Każdą nową funkcję przedstawia krótki film.
- **Twoje pliki zostają poza piaskownicą.** Piaskownica nie ma dostępu do zdjęć, dokumentów ani haseł. Nawet po jej usunięciu wszystko zostaje na miejscu.
- **Okno, terminal lub przeglądarka.** Do tych samych piaskownic masz dostęp z każdego z tych miejsc. Gdy łączysz się z serwerem przez SSH, użyj interfejsu w terminalu.
- **Połączenia na diagramach.** Animacje w aplikacji pokazują, jak łączą się ze sobą sieci i pamięć masowa.

W aplikacji możesz też zarządzać harmonogramami, sieciami i woluminami. Krótki film pokazuje, jak korzystać z każdego polecenia. Aplikacja obsługuje 18 języków.

## Pobierz

| Komputer | Wymagania | Plik |
| --- | --- | --- |
| **Mac** | Apple M3 lub nowszy, macOS 15 lub nowszy | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux (wersja zapoznawcza)** | x86_64 lub arm64 z dostępem do `/dev/kvm`. Debian 12, Ubuntu 24.04, Fedora 40 lub nowsze wersje | [`.deb` lub `.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows (wersja zapoznawcza)** | Intel lub AMD (x64), WSL2 i wirtualizacja sprzętowa | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

Przy pierwszym uruchomieniu aplikacja sprawdzi, czy komputer spełnia wymagania. Porównaj sumę kontrolną pobranego pliku z wartością w [`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS).

> [!NOTE]
> Firma Apple nie zweryfikowała jeszcze tej wersji, więc macOS blokuje pierwsze uruchomienie. Spróbuj raz otworzyć Firecrab. Następnie wybierz **Ustawienia systemowe** > **Prywatność i ochrona** i kliknij **Otwórz mimo to**.

## Twoja pierwsza piaskownica

Piaskownica to mały komputer z Linuksem, który działa wewnątrz twojego komputera.

1. Otwórz **Firecrab** i wybierz **Rozpocznij**.
2. Kliknij <kbd>+</kbd> obok pozycji **Piaskownice** i wybierz dystrybucję Linuksa.
3. Wybierz **Utwórz i włącz**.
4. Wybierz **Terminal**. Teraz pracujesz w Linuksie.

W poradniku [Pierwsze kroki](https://firecrab.dev/en/docs/start) znajdziesz opis każdego etapu. Dowiesz się też, jak korzystać z aplikacji dla systemu Linux, kontenerów i AI.

## W terminalu

Na Macu wystarczy jedno polecenie, aby otworzyć powłokę Ubuntu. Za pierwszym razem Firecrab utworzy dla ciebie piaskownicę.

```sh
firecrab shell
```

Wszystko, co wpiszesz po `--`, zostanie wykonane w piaskownicy jako jedno polecenie.

```sh
firecrab shell -- uname -a
```

Zobacz [poradnik o powłoce](public-docs/guides/shell.md) i [listę wszystkich poleceń](public-docs/reference/cli.md).

## Na serwerze z Linuksem

Polecenie i usługa działają bez aplikacji. Nie są to wersje zapoznawcze. Serwer wymaga systemd i dostępu do `/dev/kvm`. Uruchom instalator ze zwykłego konta użytkownika, bez `sudo`.

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

Następnie otwórz panel pod adresem `http://127.0.0.1:5523/`. Możesz w nim tworzyć microVM, sieci i obrazy oraz [wdrażać obrazy kontenerów jako usługi](public-docs/guides/microservices.md). Aby zainstalować nową wersję, wykonaj polecenie `sudo firecrab update --apply`.

Więcej o [instalacji](public-docs/getting-started/installation.md), [panelu](public-docs/guides/dashboard.md), [obsłudze serwera](public-docs/guides/operations.md) i [interfejsie REST API](public-docs/reference/api.md).

## Jak to działa

Każda piaskownica to microVM z własnym jądrem i dyskiem. Uruchamia ją [Firecracker](https://firecracker-microvm.github.io/). W Linuksie Firecrab korzysta bezpośrednio z KVM. W systemach macOS i Windows zarządza niewielką instalacją Debiana i uruchamia w niej piaskownice.

![W Linuksie Firecrab działa bezpośrednio, a w systemach macOS i Windows wewnątrz Debiana, którym sam zarządza.](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>Logotypy systemu Linux, firmy Apple i dystrybucji Debian pochodzą z simple-icons (CC0), a ikona koła zębatego z Lucide (ISC). Wszystkie logotypy i znaki towarowe należą do ich właścicieli.</sub>

Szczegóły znajdziesz w [opisie architektury](public-docs/reference/architecture.md).

## Znane ograniczenia

- Aplikacje dla systemów Linux i Windows są jeszcze w wersji zapoznawczej. W tym wydaniu nie testowaliśmy aplikacji dla systemu Windows ani okna w Linuksie na fizycznych komputerach.
- Nie można jeszcze współdzielić folderu między komputerem a piaskownicą.
- Aplikacje dla systemu Linux otwierają się w osobnych oknach. Nie można otworzyć aplikacji wymagających X11.
- W systemie Alpine nie można uruchomić agentów Antigravity, Cursor i Kimi.
- Niektórzy agenci AI czytają pliki lub wykonują polecenia bez pytania. W sekcji „Uprawnienia” aplikacja oznacza te czynności kropką.
- `firecrab shell` działa tylko w systemie macOS i tworzy wyłącznie piaskownice z Ubuntu.

[Wszystkie znane ograniczenia](https://firecrab.dev/en/docs/known-limits)

## Dokumentacja (po angielsku)

| | |
| --- | --- |
| [Pierwsze kroki](https://firecrab.dev/en/docs/start) | Od instalacji do otwarcia pierwszego terminala |
| [Polecenia](https://firecrab.dev/en/docs/commands) | Najczęściej używane polecenia i filmy instruktażowe |
| [Wewnątrz piaskownicy](https://firecrab.dev/en/docs/sandbox) | Piaskownice, jądra, sieci i pamięć masowa |
| [AI i jej ograniczenia](https://firecrab.dev/en/docs/ai) | Co agent może robić w piaskownicy |
| [Poradniki o serwerze i API](public-docs/README.md) | Instalacja, obsługa i rozwiązywanie problemów (po angielsku) |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | Pytania o kod źródłowy |

## Jak pomóc

Chętnie przyjmiemy zgłoszenia błędów, poprawki w dokumentacji i kod. W pliku [CONTRIBUTING.md](CONTRIBUTING.md) opisujemy, jak uruchomić Firecrab z kodu źródłowego i przetestować zmiany.

Firecrab jest darmowym programem o otwartym kodzie źródłowym, udostępnianym na licencji [Apache License 2.0](LICENSE).
