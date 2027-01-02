//! language-version: 2.5
//! tests: K27017 non-contract-import-near-miss
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=a640cab4cf078043
import /* c */ `kotlin`.collections.*

fun f() contract [returns()] {}
