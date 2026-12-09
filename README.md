# Szept

Szyfrowany komunikator tekstowy P2P: bez kont, bez numeru telefonu i bez serwera przechowującego wiadomości.

**Stan: kamień milowy 1 plus wczesne aplikacje okienkowe.** Działa rdzeń, klient terminalowy oraz aplikacje do rozmów 1:1 na Androida, Linuksa, Windows i macOS. To wersja deweloperska, jeszcze nie do poufnej komunikacji (patrz „Bezpieczeństwo”).

## Szybki start

Na obu komputerach:

```
szept init                  # tworzy tożsamość i wypisuje identyfikator
szept add ola <ID_OLI>      # identyfikator przekaż zaufanym kanałem
szept chat ola
```

Wiadomość napisana, gdy kontakt jest offline, czeka w kolejce i wychodzi po jego powrocie. Kolejka żyje na razie tylko do zamknięcia programu.

### Tryb lokalny, bez żadnych zewnętrznych serwerów

```
szept chat ola --local                           # wypisze adresy IP:PORT
szept chat ala --local --direct 192.168.1.20:PORT
```

Opcję `--direct` podaje jedna strona. Druga czeka na połączenie.

W rozmowie `/plik <ścieżka>` wysyła plik, a `/pobierz <numer>` pobiera ofertę do bieżącego katalogu.

## Pliki

Szept przesyła pliki dowolnego typu, także programy (`.exe`, `.apk`, `.deb`, `.AppImage`), bezpośrednio między urządzeniami, bez żadnego serwera z plikami:

- nadawca wysyła ofertę: nazwę, rozmiar i skrót BLAKE3; plik zostaje na jego urządzeniu;
- odbiorca pobiera go prosto od nadawcy tym samym szyfrowanym połączeniem; przerwane pobieranie wznawia się od miejsca przerwania;
- po pobraniu skrót jest sprawdzany i plik niezgodny z ofertą jest usuwany, więc podmiana po drodze albo u nadawcy nie przejdzie;
- pobrać plik może tylko kontakt, któremu go zaoferowano;
- nazwy z sieci, które mogłyby wyjść poza folder pobranych (`../`, nazwy urządzeń Windows), są odrzucane, a istniejący plik nigdy nie jest nadpisywany.

Nadawca musi mieć Szept włączony, dopóki odbiorca nie pobierze pliku. Oferty żyją do zamknięcia aplikacji, a na Androidzie wysyłany plik jest najpierw kopiowany do prywatnej pamięci aplikacji.

Programy nigdy nie otwierają się same. Przy programie od kontaktu widać ostrzeżenie i początek skrótu („odcisk”), który można porównać z nadawcą innym kanałem. Na komputerze program uruchamia się z folderu, a na Androidzie przycisk „Zainstaluj” przekazuje APK systemowemu instalatorowi, który i tak pyta o zgodę. Zdjęcia mają podgląd, a muzykę i nagrania można odtworzyć w rozmowie (na komputerze).

Pobrane pliki trafiają do `Pobrane/Szept` na komputerze i do prywatnej pamięci aplikacji na Androidzie, skąd „Zapisz jako…” kopiuje je w wybrane miejsce.

## Wiadomości głosowe, GIF-y i zdjęcie profilowe

- Gdy pole wiadomości jest puste, w miejscu przycisku „Wyślij” jest mikrofon. Nagranie wysyła „Wyślij”, a „Anuluj” (albo Esc, albo „Wstecz”) je porzuca. Najdłuższe nagranie trwa 10 minut. Android nagrywa AAC (`.m4a`); komputer to, co umie jego silnik przeglądarki (Opus w `.webm`/`.ogg` albo AAC).
- GIF-y i naklejki wstawia się z klawiatury systemowej: na Androidzie z panelu GIF-ów Gboard, SwiftKey czy klawiatury Samsunga, na komputerze przez wklejenie obrazu do pola wiadomości (także z zakładki GIF w panelu Win + . na Windows).
- Wiadomości głosowe i GIF-y są zwykłymi plikami P2P z limitem 16 MB, które aplikacja odbiorcy pobiera sama, bez naciskania „Pobierz”. Jak każdy plik czekają u nadawcy, więc nadawca musi mieć Szept włączony, dopóki nie dotrą.
- Zdjęcie profilowe ustawia się w ustawieniach (zdjęcie w prawym górnym rogu). Jest przycinane do kwadratu i zmniejszane do JPEG poniżej 48 kB. Kontakty dostają je przy każdym połączeniu, więc zmiana dotrze także do tych, którzy są teraz offline. Zdjęcia kontaktów zostają po restarcie.
- Dziesięć motywów kolorystycznych (Szept, Las, Morze, Wrzos, Bursztyn, Malina, Grafit, Koral, Lazur, Oliwka), każdy w wersji jasnej i ciemnej, z wyborem „Jak w systemie / Jasny / Ciemny”. Wybór zostaje na urządzeniu.
- Starsze wersje Szeptu pomijają głosówki, GIF-y i zdjęcia profilowe, a zwykłe wiadomości i pliki działają z nimi jak dotąd.

## Grupy, reakcje, naklejki, archiwum i nowy klucz kontaktu

- **Czat grupowy** bez serwera: wiadomość idzie od autora prosto do każdego członka (do 32 osób). Członkowie, którzy nie mają się nawzajem w kontaktach, łączą się wyłącznie w sprawach grupy: prywatnych wiadomości od siebie nie przyjmą. Grupę zmienia tylko właściciel; gdy ją opuszcza, grupa się zamyka. Zaproszenie dojdzie też do osób, które są teraz offline. Wiadomość jest „dostarczona”, gdy potwierdzą ją wszyscy. Uwaga: autor musi mieć Szept włączony, dopóki każdy odbiorca jej nie dostanie.
- **Twoje imię** w ustawieniach: widzą je kontakty i członkowie grup, którzy znają Cię tylko z grupy.
- **Reakcje i naklejki – Szeptusie.** Zamiast emotek: rodzina rysowanych wektorowo, animowanych postaci (Pierożek miłości, Ogórek, który kisi się ze śmiechu, Ziemniak w szoku, Mózg, który paruje, Kapcie, które spadły, Banan na twarzy, Śledź, który śledzi temat, Jeż najeżony, Ser z dziurami w pamięci, Budzik, który już leci…). Na każdą wiadomość – tekst, plik, głosówkę, GIF, naklejkę – można zareagować jedną z piętnastu; 27 większych scenek z podpisami wysyła się jako osobne naklejki. Starsze wersje Szeptu nie znają nowych postaci i pokażą w ich miejscu puste pole. Rysunki powstają z jednego źródła, `tools/figures.py`, które zapisuje dane dla obu aplikacji: po zmianie uruchom `python3 tools/figures.py`.
- **Nowy klucz kontaktu.** Gdy ktoś zainstaluje Szept od nowa, dostaje nowy identyfikator. Opcja „Nowy klucz” przy kontakcie przenosi go na ten identyfikator: stara rozmowa kończy się notką, nowa toczy się pod nią, a grupy, których jesteś właścicielem, też dostają nowy klucz. Sprawdź nowy identyfikator innym kanałem, bo podesłać „nowy klucz” może każdy.
- **Archiwum.** W ustawieniach: „Zapisz archiwum” tworzy jeden plik `.szept` z kontaktami, grupami, imionami, zdjęciami, rozmowami (z reakcjami, głosówkami i GIF-ami; zwykłe pliki tylko z nazwy) i Twoimi ustawieniami. Opcjonalnie zawiera klucz tożsamości – wtedy po reinstalacji „Wczytaj archiwum” przywraca ten sam identyfikator i kontakty nie muszą nic robić. Wczytanie dokłada dane do istniejących, niczego nie usuwa.
- **Szyfrowanie archiwum.** Klucz powstaje z hasła przez Argon2id ze 128 MiB pamięci i trzema przebiegami, więc każda próba odgadnięcia hasła jest kosztowna; treść szyfruje XChaCha20-Poly1305 z 256-bitowym kluczem. Ustawienia Argon2id są zapisane w nagłówku i uwierzytelnione razem z nim (nie da się ich po cichu osłabić), treść jest dopełniana do wielokrotności 64 KiB (rozmiar pliku nie zdradza, ile jest rozmów), a klucz i odszyfrowane dane są czyszczone z pamięci. Hasło musi mieć co najmniej 12 znaków i nie może być łatwe do odgadnięcia (aplikacja ocenia je na bieżąco); przycisk „Wymyśl mocne hasło” tworzy hasło z siedmiu losowych słów i liczby, ok. 66 bitów. Archiwa ze starszej wersji nadal się otwierają.
- **Twoje ustawienia** (motyw, jasność, rozmiar tekstu, dźwięki i podgląd w powiadomieniach) zapisują się same na urządzeniu. W ustawieniach można je też zapisać do zwykłego pliku `szept-ustawienia.json` i wczytać po reinstalacji albo na innym urządzeniu – format jest wspólny dla komputera i Androida. Nie zawierają nic tajnego.
- Starsze wersje Szeptu nie znają nowych ramek: nie zobaczą grup, reakcji ani naklejek, ale zwykłe wiadomości działają dalej.

## Portfel Nano (XNO), opcjonalny

Szept ma wbudowany portfel kryptowaluty [Nano](https://nano.org): przelewy bez opłat, które docierają w kilka sekund. Jest wyłączony, dopóki go nie włączysz, i bez niego komunikator działa jak dotąd.

- **Włączenie** (ustawienia → „Portfel Nano” → „Włącz”) tworzy portfel i od razu pokazuje jego 24 słowa. Aplikacja prosi o wpisanie trzech z nich, żeby upewnić się, że masz kopię; dopóki jej nie potwierdzisz, przypomina o tym na liście kontaktów.
- **Standardowy seed Nano.** 24 słowa to BIP39 z seedem jako entropią, a konto to indeks 0, tak jak w Nault i Natrium. Te same słowa otwierają ten sam portfel w każdym portfelu Nano, a słowa z innego portfela przywracają go w Szepcie („Przywróć”).
- **Seed nigdy nie przepada.** Leży w `wallet.seed` obok klucza tożsamości (prawa tylko dla właściciela) i nie jest nigdy nadpisywany: wyłączenie portfela tylko go ukrywa, a przywrócenie innego odkłada poprzedni do pliku `wallet-<czas>.seed.old`. Seed trafia też zawsze do zaszyfrowanego archiwum `.szept`, a wczytanie archiwum go przywraca.
- **Płatności w rozmowie.** Gdy portfel jest włączony, kontakty dostają Twój adres przy połączeniu, a w rozmowie z kontaktem, który też ma portfel, pojawia się przycisk Ӿ. Adres przychodzi uwierzytelnionym połączeniem od klucza kontaktu, więc nikt po drodze nie podmieni go na swój. Po wysłaniu odbiorca dostaje kartę z kwotą i hashem bloku; jego aplikacja sprawdza w sieci Nano, czy taki przelew do niego istnieje i jest potwierdzony, a fałszywą kartę oznacza jako niewiarygodną. Przelewy w grupach nie są obsługiwane.
- **Odbieranie** dzieje się samo co minutę, gdy Szept działa, i od razu po płatności od kontaktu. Można też wysłać środki na dowolny adres Nano, np. do innego portfela.
- **Dowód pracy** (antyspam Nano) liczy się na urządzeniu i równolegle jest zamawiany u węzła; wygrywa pierwszy poprawny wynik, sprawdzany lokalnie. Po każdym przelewie Szept liczy z wyprzedzeniem pracę dla następnego, żeby kolejna płatność wyszła od razu. Bez pomocy węzła wysyłka na telefonie może trwać do minuty.
- **Węzły.** Portfel rozmawia z siecią Nano przez RPC publicznych węzłów (domyślnie `rpc.nano.to`, `node.somenano.com`, `rainstorm.city`, `nanoslo.0x.no`, próbowanych po kolei) albo przez Twój własny węzeł, ustawiany w „Węzły”. Węzeł dostaje tylko podpisane bloki, nigdy klucza, ale widzi Twój adres IP i adres portfela. Połączenie z nim to HTTPS z tą samą hybrydową wymianą kluczy co reszta Szeptu; zwykłe `http://` jest dozwolone tylko dla węzła w sieci lokalnej.
- **Reprezentant** nowego konta jest losowany spośród aktywnych reprezentantów z realnym, ale nie dominującym udziałem w głosowaniu, zgodnie z zaleceniem dokumentacji Nano.

To portfel na drobne kwoty: przelewów nie da się cofnąć, a seed, jak klucz tożsamości, nie jest jeszcze szyfrowany na dysku (patrz „Bezpieczeństwo”). Starsze wersje Szeptu pomijają adresy i karty płatności.

## Języki

Szept mówi po polsku i w dziesięciu najpopularniejszych językach świata: angielskim, chińskim (uproszczonym), hindi, hiszpańskim, francuskim, arabskim, portugalskim, rosyjskim, japońskim i niemieckim. Domyślnie wybiera język systemu (a gdy go nie zna, angielski); w ustawieniach można wybrać inny. Po arabsku cały interfejs biegnie od prawej do lewej. Wybór języka trafia do pliku ustawień i do archiwum.

Teksty są w kodzie po polsku, w `t("…")`, i to polski tekst jest kluczem tłumaczenia. Tłumaczenia leżą w jednym miejscu, `i18n/<kod>.json`, wspólnym dla komputera i Androida. `python3 tools/i18n.py` zbiera wszystkie teksty z kodu, stron HTML, Szeptusiów i dźwięków, sprawdza, czy każdy język ma każdy tekst z tymi samymi `{znacznikami}`, i zapisuje dane dla obu aplikacji; `python3 tools/i18n.py missing` wypisuje, czego brakuje. Brakujące tłumaczenie pokazuje się po polsku. Nowy język to nowy plik w `i18n/` (szablon: `i18n/pl.json`) i jedna linijka w `tools/i18n.py`. Tłumaczenia przygotowała maszyna: przed szerokim wydaniem warto dać je do przejrzenia osobom, dla których to język ojczysty.

## Wspólne dla aplikacji okienkowych

- Każdy ma swój kod QR z identyfikatorem (`szept:<identyfikator>`). Kontakt dodaje się, skanując kod drugiej osoby aparatem lub kamerą internetową, wczytując obraz z kodem (na komputerze) albo wklejając identyfikator.
- Dodanie działa w jedną stronę: druga osoba też musi dodać Ciebie, bo Szept przyjmuje połączenia tylko od zapisanych kontaktów. Wyjątek to parowanie przez NFC na Androidzie, które dodaje oboje naraz (patrz niżej).
- Każdy kontakt ma osobną rozmowę. Twoje wiadomości mają status: w kolejce, wysłano (✓) i dostarczono (✓✓).
- Nowa wiadomość w rozmowie, której nie masz przed oczami, daje powiadomienie systemowe i licznik nieprzeczytanych. Powiadomienie pokazuje nadawcę z jego zdjęciem i początek wiadomości (w grupie: kto napisał). Podgląd treści można wyłączyć w ustawieniach („Dźwięk i powiadomienia”); na Androidzie zablokowany ekran i tak pokazuje tylko „Nowa wiadomość”, a treść widać po odblokowaniu, w stylu rozmowy z kilkoma ostatnimi wiadomościami.
- **Dźwięki.** Dziesięć własnych dźwięków nowej wiadomości do wyboru (Bąbelek, Psst!, Kropelka, Ćwierk, Kalimba, Kum-kum, Boing!, Monetka, Pyk, Dzyń) albo cisza, z odsłuchem w ustawieniach. Do tego „fiu” przy wysłaniu i „kaching” przy płatności Nano. Wszystkie powstają z matematyki w jednym skrypcie, `tools/sounds.py`, bez nagrań i bez zależności: po zmianie uruchom `python3 tools/sounds.py`, a pliki WAV trafią do obu aplikacji. Na komputerze dźwięk gra Szept, a powiadomienie systemowe jest ciche; na Androidzie dźwięk należy do kanału powiadomień (zmiana dźwięku tworzy nowy kanał).
- Emoji to zwykłe znaki Unicode rysowane systemową czcionką.

Wiadomości i pliki przychodzą także w tle, przez Wi‑Fi i dane mobilne: na komputerze, dopóki okno Szeptu jest otwarte (choćby zminimalizowane), na Androidzie, dopóki aplikacja nie zostanie wyłączona przyciskiem „Wyłącz” w jej powiadomieniu albo zatrzymana w ustawieniach systemu. Po zmianie sieci Szept od razu łączy się ponownie. Historia rozmów żyje w pamięci do zamknięcia aplikacji.

## Parowanie przez NFC (Android)

Dwa telefony z włączonym NFC dodają się nawzajem jednym przyłożeniem:

1. Na obu: przycisk „NFC” na górze listy kontaktów (albo „Dodaj kontakt” → „Przyłóż telefon (NFC)”).
2. Przyłóż telefony plecami do siebie i przytrzymaj chwilę. Telefon krótko zawibruje, gdy się znajdą.
3. Dalej zależy od ustawienia „Potwierdzaj kodem przed dodaniem kontaktu” (ustawienia → „Parowanie przez NFC”):
    - **włączone (domyślnie):** na obu ekranach jest sześciocyfrowy kod. Jeśli jest ten sam, każdy naciska „Kod się zgadza, dodaj” (nazwę kontaktu można zmienić). Jeśli kody się różnią, nie dodawaj: ktoś mógł się wtrącić;
    - **wyłączone:** kontakt zapisuje się od razu pod imieniem, które podał drugi telefon (pierwszym słowem, z numerem, gdy jest zajęte), a okno się zamyka. Całość trwa zwykle około sekundy.

Okno, w którym nic się nie dzieje, zamyka się samo po 2 minutach.

Android nie ma już NFC między telefonami (Android Beam zniknął), więc jeden telefon udaje kartę zbliżeniową (host card emulation), a drugi ją czyta. Nikt nie musi wybierać, kto jest kim: przy otwartym oknie parowania każdy telefon zmienia rolę w losowych chwilach i przyłożone telefony trafiają na przeciwne role w ułamku sekundy. Telefon bez emulacji kart tylko czyta, więc z drugim telefonem z pełnym NFC nadal się sparuje.

Jak to jest zabezpieczone (`crates/core/src/pairing`):

- **Szyfrowanie.** Telefony uzgadniają świeże klucze tą samą hybrydą co połączenia Szeptu: X25519 razem z ML-KEM-768 (FIPS 203), przez HKDF-SHA256 solone skrótem całej rozmowy. Identyfikatory i imiona idą tylko zaszyfrowane ChaCha20-Poly1305, więc ktoś, kto tylko podsłuchuje z anteną, widzi wyłącznie jednorazowe klucze, a nagranie przyłożenia pozostaje tajne nawet dla przyszłego komputera kwantowego. Telefon przyłożony do Twojego przy otwartym oknie parowania (albo udający taki telefon czytnik) pozna jednak Twój identyfikator i imię: po to jest to okno.
- **Obustronne uwierzytelnienie.** Każdy telefon podpisuje kluczem tożsamości Ed25519 skrót wymiany z jednorazowymi kluczami obu stron (czytający dodatkowo całość i identyfikator drugiego telefonu). Nikt nie poda cudzego identyfikatora, a nagrane wiadomości nie zadziałają w innej wymianie. Czwarta wiadomość potwierdza, że druga strona przyjęła parowanie.
- **Kod do porównania.** Przed tym, kto stanąłby pośrodku z własnym sprzętem i prowadził osobną wymianę z każdym telefonem, chroni kod liczony ze wszystkich przesłanych danych. Czytający telefon zobowiązuje się do swojej ostatniej losowej wartości (wysyła jej skrót), zanim zobaczy odpowiedź, więc atakujący nie może szukać kluczy, przy których kody się zgodzą: trafia raz na milion na parę wymian. Jedno otwarcie okna przyjmuje najwyżej 5 prób w każdej roli (liczą się tylko telefony, które odpowiedziały jak Szept), więc atakujący, który zestawia kolejne wymiany, ma najwyżej 25 par, czyli szansę około 1 : 40 000 na jedno otwarcie okna po obu stronach. Kontakt zapisuje się dopiero po potwierdzeniu kodu. Gdy potwierdzanie kodem jest wyłączone, ta ochrona nie działa: szyfrowanie i podpisy zostają, ale ktoś ze specjalnym sprzętem, który przekazuje przyłożenie między telefonami, mógłby wtrącić się w połączenie.
- **Wąskie okno.** Telefon odpowiada na przyłożenie tylko przy otwartym oknie parowania, na odblokowanym ekranie i z Szeptem na pierwszym planie; w każdej innej chwili usługa NFC odpowiada dokładnie tak, jak Android, gdy żadna aplikacja nie zna tego identyfikatora, więc obcy czytnik nie pozna nawet, że masz Szept. Okno zamyka się samo po 2 minutach. Jedna wymiana trwa najwyżej 10 sekund i 64 polecenia (po obu stronach), nieudana kończy się na dobre (kolejne przyłożenie zaczyna od nowa z nowymi kluczami), a po udanej telefon nie odpowiada już nikomu.
- **Tylko prawdziwe przyłożenia.** Inna aplikacja na telefonie może wysłać Szeptowi intencję udającą tag NFC. Szept przyjmuje tylko intencje z losowym znacznikiem, nowym przy każdym otwarciu okna, który zna wyłącznie system NFC. Karta płatnicza w etui czy inny tag nie zużywa prób, a klucz ML-KEM drugiego telefonu przechodzi kontrolę z FIPS 203.
- **Twarde granice.** Każda wiadomość ma stałą albo ograniczoną długość, kawałki muszą przyjść po kolei, a uszkodzone lub obce polecenia kończą wymianę. Sekrety wymiany są czyszczone z pamięci. Kotlin tylko przenosi bajty: klucz tożsamości nie wychodzi z Rusta.

Testy w `crates/core/src/pairing` sprawdzają m.in. podmianę dowolnego bajtu, powtórzenie nagranych wiadomości, parowanie z samym sobą, zalewanie danymi i atak pośrodku, który kończy się różnymi kodami.

Ograniczenia:

- Kod chroni przed kimś pośrodku, ale nie przed tym, że sam przyłożysz telefon do niewłaściwej osoby. Imię w oknie to tylko to, co podał drugi telefon (znaki, które odwracają albo ukrywają tekst, są z niego usuwane), więc nie dowodzi, kim ktoś jest.
- Telefon w roli karty uznaje parowanie po trzeciej wiadomości, czytający po czwartej. Jeśli telefony rozsuną się dokładnie wtedy, parowanie uda się tylko na jednym z nich. Otwórzcie okno na obu jeszcze raz i przyłóżcie telefony: telefon, który już ma kontakt, tylko to potwierdzi, a drugi go doda.
- Bez potwierdzania kodem każdy telefon przyłożony do Twojego przy otwartym oknie zostanie dodany do kontaktów. Okno otwieraj tylko wtedy, gdy chcesz kogoś dodać.
- Na komputerze i w kliencie terminalowym nie ma NFC; tam kontakty dodaje się jak dotąd.

## Android

Aplikacja (`android/`, Kotlin i Jetpack Compose) korzysta z rdzenia w Ruście przez wygenerowane wiązania UniFFI. Skaner kodów to ZXing (Apache 2.0, bez usług Google), wybór emoji to systemowy `EmojiPickerView` z AndroidX. Aparat jest opcjonalny: bez niego identyfikator się wkleja.

W tle działa usługa pierwszoplanowa typu „remote messaging” (przewidziana w Androidzie dla komunikatorów), widoczna jako ciche, stałe powiadomienie z przyciskiem „Wyłącz”. Zsunięcie aplikacji z listy ostatnich jej nie zatrzymuje. Szept nie korzysta z Google FCM, więc na telefonach, które agresywnie oszczędzają baterię, warto pozwolić mu działać bez optymalizacji (aplikacja sama o to zapyta). Utrzymywanie połączenia zużywa trochę baterii.

Podpis APK:

- Wydania (`szept-android.apk`) podpisuje stały klucz z sekretów GitHub Actions (`SZEPT_KEYSTORE_BASE64`, `SZEPT_KEYSTORE_PASSWORD`, `SZEPT_KEY_ALIAS`, `SZEPT_KEY_PASSWORD`), więc nowsza wersja instaluje się na starszą i zachowuje tożsamość, kontakty i portfel. Klucz utworzysz poleceniem `keytool -genkeypair -v -keystore szept.jks -alias szept -keyalg RSA -keysize 4096 -validity 10000` i nie trzymasz go w repozytorium. Tag `v*` bez tych sekretów kończy się błędem.
- Zwykłe buildy bez sekretów dają `szept-android-debug.apk`: podpisany kluczem debug, innym przy każdym buildzie, tylko do testów. Przejście z wersji debug na wydanie wymaga jednorazowego odinstalowania (razem z tożsamością, kontaktami i portfelem – zapisz wcześniej seed portfela).

Build lokalny: `bash scripts/build-android.sh` (wymaga Android SDK i NDK, JDK 17 lub 21 oraz `cargo install cargo-ndk`). APK trafia do `android/app/build/outputs/apk/debug/` albo, z ustawionym `SZEPT_KEYSTORE_FILE` i pozostałymi zmiennymi `SZEPT_KEY*`, do `android/app/build/outputs/apk/release/`. Architektury: arm64-v8a (telefony) i x86_64 (emulator).

## Linux, Windows i macOS

Aplikacja (`crates/desktop`, [Tauri 2](https://tauri.app)) ma okno z kontaktami i osobne okno dla każdej rozmowy. Interfejs to strony HTML w systemowym silniku przeglądarki, więc emoji wyglądają jak w reszcie systemu, a na Windows (Win + .) i macOS (Ctrl + Cmd + Spacja) działa systemowy wybór emoji. Kody QR odczytuje [jsQR](https://github.com/cozmo/jsQR) (Apache 2.0) lokalnie, bez wysyłania obrazu dokądkolwiek.

Paczki z CI:

- Linux: AppImage i .deb, dla dystrybucji z glibc 2.35 i nowszą (Ubuntu 22.04+, Debian 12+, Fedora 36+). Kamera i dźwięk wymagają wtyczek GStreamera; AppImage ma je w środku, a .deb doinstaluje `gstreamer1.0-plugins-good` i `gstreamer1.0-libav` (to drugie odtwarza głosówki z Androida, nagrane w AAC).
- Windows 10 i 11: instalator `-setup.exe`. Korzysta z WebView2, który jest w systemie.
- macOS 12+ na procesorach Apple: `.dmg`, podpisany tylko lokalnie (ad hoc). Przy pierwszym uruchomieniu kliknij aplikację z wciśniętym Ctrl i wybierz „Otwórz”.

Aplikacja okienkowa ma własną tożsamość, osobną od klienta terminalowego.

Build lokalny: w `crates/desktop` uruchom `npm ci`, a potem `npx tauri build`. Na Linuksie potrzebne są `libwebkit2gtk-4.1-dev`, `libxdo-dev` i `librsvg2-dev`.

## Sieć i „brak serwera”

- Urządzenia łączą się bezpośrednio przez QUIC ([iroh](https://github.com/n0-computer/iroh)), adresowane kluczem publicznym.
- W trybie domyślnym pomagają dwa rodzaje publicznych serwerów projektu iroh: wyszukiwanie adresu po kluczu oraz przekaźnik (relay) dla sieci, których NAT nie da się przebić. Widzą, kto z kim się łączy, nie widzą treści. Własny przekaźnik (`iroh-relay`) ustawisz w aplikacji: Ustawienia → Sieć. Tam też jest tryb „tylko przez przekaźnik”, w którym kontakty nie poznają Twojego adresu IP (przekaźnik nadal go widzi).
- W trybie `--local` program nie kontaktuje się z niczym poza rozmówcą.
- Włączony portfel Nano łączy się dodatkowo z węzłem Nano (patrz „Portfel Nano”). Wyłączony nie łączy się z niczym.

## Bezpieczeństwo

Co jest:

- tożsamość to para kluczy Ed25519 generowana na urządzeniu;
- połączenie jest szyfrowane end-to-end (TLS 1.3 w QUIC, rustls z aws-lc-rs), obie strony dowodzą swojego klucza Ed25519, także gdy pakiety idą przez przekaźnik;
- obie strony dowodzą też klucza postkwantowego ML-DSA-65 (NIST FIPS 204), zaraz po uzgodnieniu TLS (protokół `komunikator/chat/1`, `crates/core/src/pq.rs`). Każda podpisuje wartość wyprowadzoną z tej konkretnej sesji TLS (eksporter kluczy, RFC 8446 §7.5), swoją rolę i oba identyfikatory, więc podpisu nie da się przenieść na inne połączenie. Klucz kontaktu jest zapamiętywany przy pierwszym połączeniu (`pq_keys.json`); inny klucz później albo powrót kontaktu, który już go dowiódł, do starego protokołu kończy się odrzuceniem połączenia i ostrzeżeniem. Numer bezpieczeństwa (12 grup po 5 cyfr, menu kontaktu → „Bezpieczeństwo”) obejmuje oba klucze obu stron; po porównaniu osobiście kontakt jest oznaczony jako zweryfikowany. Klucz ML-DSA jest wyprowadzany z ziarna klucza Ed25519, więc archiwa i przywracanie działają bez zmian: komputer kwantowy odzyskuje z klucza publicznego Ed25519 skalar, nigdy ziarno. Ze starszymi wersjami Szept łączy się jak dotąd (`komunikator/chat/0`), dopóki kontakt nie dowiódł klucza postkwantowego;
- wymiana kluczy jest hybrydowa i odporna na komputery kwantowe: X25519MLKEM768, czyli X25519 połączone z ML-KEM-768 (NIST FIPS 203). Nagrany dziś ruch pozostaje tajny, dopóki nie zostaną złamane oba algorytmy. Dwa urządzenia z Szeptem zawsze uzgadniają hybrydę, a podpisane uzgadnianie TLS 1.3 nie pozwala atakującemu zepchnąć ich do samego X25519. Klasyczne grupy zostają tylko dla serwerów pomocniczych iroh i starszych wersji Szeptu. Test w `crates/core/src/crypto.rs` sprawdza to na prawdziwym połączeniu z węzłem, który przyjmuje wyłącznie hybrydę;
- dane w połączeniu chroni AES-GCM albo ChaCha20-Poly1305, z nowymi kluczami dla każdego połączenia (forward secrecy);
- połączenia przyjmowane są tylko od osób z listy kontaktów;
- parowanie przez NFC jest szyfrowane hybrydą X25519 + ML-KEM-768, obie strony podpisują wymianę kluczem tożsamości, a kod do porównania wykrywa kogoś pośrodku (patrz „Parowanie przez NFC”);
- pliki idą bezpośrednio między urządzeniami i są sprawdzane skrótem BLAKE3;
- historia rozmów nie jest nigdzie zapisywana: znika po zamknięciu aplikacji;
- limity rozmiaru ramek i wiadomości;
- `unsafe` zabroniony w rdzeniu i kliencie terminalowym (most `crates/ffi` zawiera go tylko w kodzie generowanym przez UniFFI);
- na Androidzie klucz tożsamości (`identity.key`) i seed portfela Nano (`wallet.seed`) są zaszyfrowane na dysku (ChaCha20-Poly1305, `crates/core/src/sealed.rs`) kluczem urządzenia, który leży wyłącznie opakowany kluczem AES-256 z Android Keystore (w StrongBox, gdy telefon go ma; `DeviceKey.kt`). Kopia plików aplikacji, np. z obrazu pamięci, nie otworzy się na innym telefonie. Pliki ze starszych wersji są szyfrowane przy pierwszym uruchomieniu, a jawna kopia jest najpierw nadpisywana zerami;
- na Androidzie domyślnie zablokowane zrzuty i nagrywanie ekranu oraz podgląd w „ostatnich” (ustawienia → „Prywatność ekranu”), a przyciski „Kod się zgadza, dodaj” i „Wyślij … XNO” ignorują dotknięcia przez nakładki innych aplikacji;
- wydania mają atestację pochodzenia SLSA (`gh attestation verify <plik> --repo z0z6/szept`), a obok APK leży odcisk certyfikatu podpisu (`szept-android-cert.txt`) do porównania z `apksigner verify --print-certs`;
- CI codziennie sprawdza zależności (`cargo deny`: znane podatności RustSec, wycofane wersje, wyłącznie crates.io). Zgłaszanie podatności: `SECURITY.md`.

Czego jeszcze nie ma:

- Double Ratchet nad transportem (ochrona wiadomości czekających w kolejce i zapisanych);
- szyfrowania klucza na dysku w aplikacji okienkowej i kliencie terminalowym: tam `identity.key` i `wallet.seed` leżą jak dotąd z prawami tylko dla właściciela (magazyn kluczy systemu – Secret Service, Keychain, Credential Manager – to następny krok). Pobrane pliki leżą w zwykłym folderze na każdym systemie. Przed kimś, kto dostanie Twój komputer do ręki, chroni tam tylko szyfrowanie całego dysku (LUKS, BitLocker, FileVault) i blokada ekranu;
- postkwantowego uwierzytelnienia przy pierwszym połączeniu z kontaktem: klucz ML-DSA jest zapamiętywany przy pierwszym kontakcie (zaufanie przy pierwszym użyciu), a parowanie NFC i kod QR przenoszą na razie tylko identyfikator Ed25519. Pełną pewność daje porównanie numeru bezpieczeństwa;
- ukrycia metadanych przed serwerami pomocniczymi: przekaźnik i wyszukiwanie adresów widzą, kto z kim się łączy (własny przekaźnik ogranicza to do serwera, któremu ufasz; tryb „tylko przez przekaźnik” ukrywa adres IP przed kontaktami);
- niezależnego audytu.

## Budowanie

Wymagany Rust z `rust-toolchain.toml` (rustup pobierze go sam).

```
cargo test --workspace
cargo build --release -p komunikator-cli    # target/release/szept
```

GitHub Actions (`.github/workflows/ci.yml`) przy każdym pushu sprawdza format, clippy i testy oraz buduje klienta terminalowego dla Linuksa, Windows i macOS, aplikację okienkową dla tych samych systemów i APK dla Androida. Tag `v*` publikuje je jako release z sumami SHA-256. Akcje są przypięte do konkretnych commitów, a Dependabot zgłasza ich aktualizacje.

## Układ repozytorium

```
crates/core     biblioteka: tożsamość, kontakty, protokół, sieć, parowanie NFC
crates/nano     portfel Nano: seed i 24 słowa, adresy, bloki, dowód pracy, RPC
i18n            tłumaczenia: jeden plik JSON na język
tools           źródła Szeptusiów, dźwięków i tłumaczeń (figures.py, sounds.py, i18n.py)
crates/cli      klient terminalowy
crates/ffi      most dla aplikacji graficznych (UniFFI): kolejka, ponawianie połączeń, kody QR
crates/desktop  aplikacja okienkowa na Linuksa, Windows i macOS (Tauri)
android         aplikacja na Androida
scripts         skrypt budujący APK
```

## Plan

1. ~~Rdzeń i czat 1:1 w terminalu~~
2. Double Ratchet, trwała kolejka, zaszyfrowana baza (SQLCipher), klucz w magazynie systemowym
3. ~~Kody QR, powiadomienia, aplikacja okienkowa na desktop~~; Android: usługa w tle, podpisywanie własnym kluczem
4. Załączniki i lokalny sejf na materiały
5. Backend Proton Drive, grupy, wiele urządzeń

## Licencja

GPL-3.0-or-later, pełny tekst w pliku `LICENSE`.
