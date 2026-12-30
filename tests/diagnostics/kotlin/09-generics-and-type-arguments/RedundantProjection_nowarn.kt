//! verdict: kotlinc 2.4.20 accept h=eff2e96833b5bac9
//! tests: K09018 nowarn
//! options: -nowarn
//! expect: none
class Out<out T>
fun f(x: Out<out String>) {}
