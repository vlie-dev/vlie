//! verdict: kotlinc 2.4.20 accept h=6dc2ac9d5251c2d0
//! tests: K09013 non-nullable-type-argument-to-k-class
//! expect: none
import kotlin.reflect.KClass

fun f(k: KClass<String>) {}
