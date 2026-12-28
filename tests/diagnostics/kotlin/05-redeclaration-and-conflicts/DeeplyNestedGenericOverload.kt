//! verdict: kotlinc 2.4.20 reject h=e40ef771286910cf CONFLICTING_OVERLOADS@2:1 CONFLICTING_OVERLOADS@3:1
fun deep(x: List<List<List<List<List<List<List<List<List<Int>>>>>>>>>) {}
fun deep(y: List<List<List<List<List<List<List<List<List<Int>>>>>>>>>) {}
 // ^^^^ K05003 deeply-nested-generic-params
