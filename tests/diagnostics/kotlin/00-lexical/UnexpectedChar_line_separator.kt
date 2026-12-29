//! verdict: kotlinc 2.4.20 reject h=66c3efa3c8d04636 MUST_BE_INITIALIZED@3:1 SYNTAX@3:4 SYNTAX@3:5 MUST_BE_INITIALIZED_OR_BE_ABSTRACT@11:5 SYNTAX@11:8 SYNTAX@11:9
//! tests: K00001 line-separator
val first = 1
//~^ K02026
// ^ K01009
// ^ K00001 line-separator
 // ^ K01020
       // ^ K01020
         // ^ K01020
class Scope {
    val second = 2
 // ^ K02026
    // ^ K01009
    // ^ K00001 line-separator
     // ^ K01024
            // ^ K01024
              // ^ K01024
}
