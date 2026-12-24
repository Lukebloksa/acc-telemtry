# Ukázková data

`ukazka-spa.json` obsahuje tvar okruhu Spa po 10 metrech a pět vymyšlených kol Mercedesu-AMG GT3.

- **Tvar trati (`x`, `y`)** pochází z [TUMFTM racetrack-database](https://github.com/TUMFTM/racetrack-database),
  licence LGPL-3.0. Body jsou přepočítané na rozestup 10 m, posunuté na startovní čáru a zaokrouhlené na metry.
- **Rychlost, plyn, brzda, volant a kvalty** jsou vymyšlené. Nejsou z ACC ani od skutečného jezdce.
- **Stopa a výška trati** se dopočítávají v `src/demo/line.rs`. Stopa je vypočtená nejplynulejší čára, výška je odhad podle
  známého převýšení Spa.
