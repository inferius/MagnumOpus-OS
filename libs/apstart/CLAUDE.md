# apstart

Dohoda bootovacího CPU (BSP) a startujícího CPU (AP) nezávislá na architektuře, oddělená od jádra kvůli testům na hostiteli. Používá ji `kernel/src/smp/`.

- `Claim` - převzetí startu: BSP čeká s termínem, AP se ohlásí CASem; po termínu BSP start zruší a pozdní AP dostane `false` (musí se zastavit).
- `ClockSync` - kola měření posunu čítače cyklů (x86 TSC) a předání korekce (OFFERED -> TAKEN/DROPPED CASem).

## Invarianty

- Žádné čekání bez termínu; o výsledku rozhoduje vždy jedna atomická operace, takže se obě strany shodnou.
- Zprávy nesou index CPU (`>= 1`): opožděný AP nikdy neodpoví na měření jiného CPU.
- Bez času systému: čas (ns) a čítač předává volající (testy vlákny se zdržením).

## Testy

`cargo test -p apstart` (vlákna hrají BSP a AP; závodní testy běží stovky kol, na přetíženém hostiteli i minuty).
