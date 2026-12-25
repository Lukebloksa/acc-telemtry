# ACC Telemetry

Aplikace pro Windows, která nahrává kola z Assetto Corsa Competizione a ukáže, kde ztrácíš čas.

![Okno aplikace s ukázkovými daty](docs/okno.png)

## Spuštění

Stačí jeden soubor `acc-telemetrie.exe`, nic se neinstaluje.

1. Spusť ho. Windows možná napíše „Systém Windows ochránil váš počítač“, protože program není podepsaný. Klikni na
   **Další informace** a potom **Přesto spustit**.
2. Bez hry klikni na **Try demo**. Za chvíli se vlevo objeví osm ukázkových kol.
3. Klikni vpravo na zatáčku. Obě auta z ní vyjedou zároveň a uvidíš, kde jedno ztrácí.
4. Se hrou nech okno otevřené a jezdi. Kola se ukládají sama.

Firewall se ptát nemá proč, aplikace se nikam nepřipojuje. Ze hry jen čte a nijak do ní nezasahuje.

## Co umí

- **Nahrávání:** každé kolo zvlášť, s autem, tratí, časem, podmínkami a platností.
- **3D souboj:** dvě auta jedou tvoje a srovnávací kolo zároveň. Čtyři kamery, zpomalení, čáry na silnici ukazují
  stopu obou aut, široká čára znamená brzdění. Tažením myši se kamera otáčí, kolečkem přibližuje, dvojklik ji vrátí.
- **Porovnání dvou kol** podle pozice na trati: časová ztráta, rychlost, plyn, brzda, volant.
- **Mapa trati:** červená je ztráta, zelená zisk.
- **Zatáčky** seřazené podle ztraceného času. Kliknutím se zatáčka přiblíží a přehrává dokola.

Neplatná, zajížděcí a boxová kola se uloží, ale do porovnání nejdou. Kola jsou v `%LOCALAPPDATA%\ACC Telemetry\laps`.

Hra neposílá, jak trať vypadá. Silnice ve 3D je proto postavená z nejrychlejšího kola a její šířka, obrubníky a únikové
zóny jsou odhad. Stromy a svodidla jsou jen kulisa. Souboj se sám zastaví, když vyjedeš na trať, ať hře nebere výkon.

Na skutečné hře zatím aplikace vyzkoušená není. Co zbývá ověřit, je v [docs/sdilena-pamet.md](docs/sdilena-pamet.md).

## Vývoj

Je potřeba [Rust](https://rustup.rs).

```sh
cargo run --release   # spustí aplikaci
cargo test            # testy
```

- `crates/core` čte hru, skládá a ukládá kola a počítá porovnání.
- `crates/app` je okno. Barvy a písma jsou v `theme.rs`, rozvržení v `app.rs`, 3D ve složce `scene`.
- `tools/car` vyrábí model auta (`car.bin`) a `tools/trees` obrázky větví a listí (`foliage.bin`). Python je potřeba jen
  při jejich změně.

Hotové `.exe` je na GitHubu v záložce **Actions** u každého běhu dole v části *Artifacts*.

## Cizí části

Model auta je vlastní, jen podle proporcí vozů GT3 s motorem vpředu. Není ze hry ani od výrobce.

- Písmo [Barlow](https://github.com/jpt/barlow), licence [OFL 1.1](crates/app/assets/fonts/OFL.txt).
- Tvar okruhu Spa z [TUMFTM racetrack-database](https://github.com/TUMFTM/racetrack-database), licence LGPL-3.0,
  viz [popis ukázkových dat](crates/core/assets/README.md).
