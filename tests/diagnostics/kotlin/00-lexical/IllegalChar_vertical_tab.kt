//! verdict: kotlinc 2.4.20 reject h=8f8a599f40c2ad55 MUST_BE_INITIALIZED@3:1 SYNTAX@3:4 SYNTAX@3:5 MUST_BE_INITIALIZED_OR_BE_ABSTRACT@11:5 SYNTAX@11:8 SYNTAX@11:9
//! tests: K00002 vertical-tab
valfirst = 1
//~^ K02026
// ^ K01009
// ^ K00002 vertical-tab
 // ^ K01020
       // ^ K01020
         // ^ K01020
class Scope {
    valsecond = 2
 // ^ K02026
    // ^ K01009
    // ^ K00002 vertical-tab
     // ^ K01024
            // ^ K01024
              // ^ K01024
}
