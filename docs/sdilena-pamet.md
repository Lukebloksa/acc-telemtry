# Sdílená paměť ACC

ACC za běhu zveřejňuje data ve třech blocích sdílené paměti Windows. Aplikace je otevírá jen pro čtení.

| Blok | Obsah |
| --- | --- |
| `Local\acpmf_physics` | pedály, volant, rychlost, přetížení, pneumatiky |
| `Local\acpmf_graphics` | stopky, počet kol, pozice na trati, platnost kola, boxy |
| `Local\acpmf_static` | auto, trať, verze hry |

Pořadí polí je v `crates/core/src/shared_memory.rs`.

## Odkud je struktura

Oficiální popis je PDF „ACC Shared Memory Documentation“ ve
[vlákně na fóru Kunosu](https://www.assettocorsa.net/forum/index.php?threads/acc-shared-memory-documentation.59965/).
**Samotné PDF se při vývoji nepodařilo otevřít.** Pořadí a typy polí jsou proto porovnané ze tří nezávislých
přepisů:

1. [hlavička v C++ na fóru PureBasic](https://www.purebasic.fr/english/viewtopic.php?p=542071) (starší verze, část polí)
2. [acctelemetry-go](https://pkg.go.dev/github.com/sparkoo/acctelemetry-go)
3. [accsharedmemory v C#](https://github.com/rsys-dev/accsharedmemory/blob/master/Graphics.cs) (blok graphics)

Ve všem, co aplikace čte, se shodují v pořadí i velikosti. Neshody:

- `fuelXLap` má v prvním přepisu jiný typ. Velikost je stejná a aplikace ho nečte.
- `maxTurboBoost` v bloku static je jednou jedno číslo, jindy čtyři. Proto se odtud čte jen auto, trať a verze a délka
  trati se počítá z rychlosti a času.
- `GlobalWhite` v bloku graphics někde chybí. Proto se nic za ním (přilnavost, déšť) nečte.

## Co je potřeba ověřit na skutečné hře

- [ ] Kola se ukládají a jejich čas sedí s hrou.
- [ ] Neplatné kolo, výjezd z boxů a zajetí do boxů se správně označí.
- [ ] Kdy přesně hra přepne počet kol, stopky a `iLastTime`. Aplikace na to má vteřinu rezervu.
- [ ] Jestli hra započítá i neplatné kolo.
- [ ] Rozsah volantu (`steerAngle`) a směr spojky (`clutch`).
- [ ] Jednotky a význam `tc`, `abs`, `tcinAction` a `absInAction`. Ukládají se všechny čtyři tak, jak přijdou.
- [ ] Mapa ani 3D trať nejsou zrcadlově převrácené.
- [ ] Výška `y` v `carCoordinates` je v metrech a kopce ve 3D sedí s hrou.
- [ ] Vliv na FPS.
