# Bezpieczeństwo Szeptu

## Zgłaszanie podatności

Nie zgłaszaj podatności w publicznych issue. Użyj prywatnego zgłoszenia na GitHubie:
zakładka **Security** → **Report a vulnerability** w repozytorium `z0z6/szept`.

Napisz, czego dotyczy błąd (wersja, system), jak go odtworzyć i co pozwala zrobić atakującemu.
Potwierdzenie przyjęcia: w ciągu 7 dni. Poprawka krytycznego błędu: tak szybko, jak to możliwe,
zwykle w nowym wydaniu w ciągu 30 dni. Zgłaszający jest wymieniany w notatce do wydania, jeśli chce.

Wspierana jest tylko najnowsza wersja z zakładki Releases.

## Model zagrożeń w skrócie

Szept chroni:

- **treść rozmów w sieci**, także przed nagraniem dziś i odszyfrowaniem przyszłym komputerem kwantowym
  (TLS 1.3 w QUIC, hybryda X25519MLKEM768);
- **przed podszyciem się pod kontakt** w sieci, także przyszłym komputerem kwantowym: obie strony
  dowodzą klucza Ed25519 i klucza ML-DSA-65 związanego z sesją TLS; zmieniony klucz albo wymuszanie
  starszego protokołu kończy się odrzuceniem połączenia. Numer bezpieczeństwa do porównania osobiście;
  parowanie NFC z kodem do porównania;
- **przed obcymi połączeniami** (tylko kontakty z listy);
- **na Androidzie: klucz tożsamości i seed Nano na dysku** (zaszyfrowane kluczem z Android Keystore),
  zrzuty ekranu i nakładki innych aplikacji.

Szept nie chroni (jeszcze):

- przed kimś, kto przejmie odblokowane urządzenie albo ma na nim uprawnienia roota;
- klucza na dysku w aplikacji okienkowej i kliencie terminalowym (tam: szyfrowanie całego dysku);
- przy pierwszym połączeniu z kontaktem klucz ML-DSA jest przyjmowany bez sprawdzenia (zaufanie przy
  pierwszym użyciu), dopóki nie porównacie numeru bezpieczeństwa;
- metadanych: serwery pomocnicze iroh widzą, kto z kim się łączy (własny przekaźnik i tryb „tylko przez
  przekaźnik” ograniczają to w ustawieniach sieci);
- wiadomości po stronie odbiorcy (brak Double Ratchet nad transportem).

Kod nie przeszedł niezależnego audytu.

## Sprawdzanie pobranych plików

Każde wydanie ma:

- `SHA256SUMS` – sumy kontrolne wszystkich plików: `sha256sum -c SHA256SUMS`;
- atestację pochodzenia SLSA – dowód, że plik zbudował workflow CI z konkretnego commita:
  `gh attestation verify szept-android.apk --repo z0z6/szept`;
- `szept-android-cert.txt` – odcisk certyfikatu, którym podpisano APK. Porównaj z
  `apksigner verify --print-certs szept-android.apk`. Każda aktualizacja musi mieć ten sam odcisk.
