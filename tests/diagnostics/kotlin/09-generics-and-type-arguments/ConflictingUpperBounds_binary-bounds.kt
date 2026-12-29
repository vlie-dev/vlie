//! verdict: kotlinc 2.4.20 reject h=dd54114ed22f021d ONLY_ONE_CLASS_BOUND_ALLOWED@3:56
//! tests: K09008 binary-bounds
fun <T> f() where T : java.util.ArrayList<String>, T : java.util.LinkedList<String> = Unit //~ K09008
