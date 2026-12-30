//! tests: K27017 body-contract
//! language-version: 2.5
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=22d2033369263b87
import kotlin.contracts.*
@OptIn(ExperimentalContracts::class)
fun f(x: Any?): Boolean { contract { returns(true) implies (x != null) }; return x != null }
