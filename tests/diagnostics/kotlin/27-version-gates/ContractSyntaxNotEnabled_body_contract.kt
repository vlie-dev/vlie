//! tests: K27017 body-contract
//! language-version: 2.5
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=77ce0cf6dbc2f1e8
import kotlin.contracts.*
@OptIn(ExperimentalContracts::class)
fun f(x: Any?): Boolean { contract { returns(true) implies (x != null) }; return x != null }
