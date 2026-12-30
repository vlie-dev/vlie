//! verdict: kotlinc 2.4.20 reject h=6083127538a47724 MUST_BE_INITIALIZED@3:1 SYNTAX@3:6 MUST_BE_INITIALIZED@9:1 SYNTAX@9:6 MUST_BE_INITIALIZED@16:1 SYNTAX@16:6
//! tests: K00001 no-identifier-part
val á = 1
//~^ K02026
  // ^ K00001 no-identifier-part
  // ^ K01020
    // ^ K01020
      // ^ K01020
val b‿c = 2
//~^ K02026
  // ^ K00001 no-identifier-part
  // ^ K01020
   // ^ K01020
     // ^ K01020
       // ^ K01020
val dⅧ = 3
//~^ K02026
  // ^ K00001 no-identifier-part
  // ^ K01020
    // ^ K01020
      // ^ K01020
