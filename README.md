# ACC Telemetry

Aplikace pro Windows, která nahrává kola z Assetto Corsa Competizione a ukáže, kde ztrácíš čas.

![Okno aplikace s ukázkovými daty](docs/okno.png)

## Spuštění

Stačí jeden soubor `acc-telemetrie.exe`, nic se neinstaluje.

1. Spusť ho. Windows možná napíše „Systém Windows ochránil váš počítač“, protože program není podepsaný. Klikni na
   **Další informace** a potom **Přesto spustit**.
2. Bez hry klikni na **Try demo**. Za chvíli se vlevo objeví osm ukázkových kol.
3. Se hrou nech okno otevřené a jezdi. Kola se ukládají sama.

Firewall se ptát nemá proč, aplikace se nikam nepřipojuje. Ze hry jen čte a nijak do ní nezasahuje.

## Co umí

- **Nahrávání:** každé kolo zvlášť, s autem, tratí, časem, podmínkami a platností.
- **Porovnání dvou kol** podle pozice na trati: časová ztráta, rychlost, plyn, brzda, volant.
- **Mapa trati:** červená je ztráta, zelená zisk.
- **Zatáčky** seřazené podle ztraceného času. Kliknutím se na zatáčku přiblíží grafy.

Neplatná, zajížděcí a boxová kola se uloží, ale do porovnání nejdou. Kola jsou v `%LOCALAPPDATA%\ACC Telemetry\laps`.

Na skutečné hře zatím aplikace vyzkoušená není. Co zbývá ověřit, je v [docs/sdilena-pamet.md](docs/sdilena-pamet.md).

## Vývoj

Je potřeba [Rust](https://rustup.rs).

```sh
cargo run --release   # spustí aplikaci
cargo test            # testy
```

- `crates/core` čte hru, skládá a ukládá kola a počítá porovnání.
- `crates/app` je okno. Barvy a písma jsou v `theme.rs`, rozvržení v `app.rs`.

Hotové `.exe` je na GitHubu v záložce **Actions** u každého běhu dole v části *Artifacts*.

## Cizí části

- Písmo [Barlow](https://github.com/jpt/barlow), licence [OFL 1.1](crates/app/assets/fonts/OFL.txt).
- Tvar okruhu Spa z [TUMFTM racetrack-database](https://github.com/TUMFTM/racetrack-database), licence LGPL-3.0,
  viz [popis ukázkových dat](crates/core/assets/README.md).
