// A `Nothing` call ends only the path it is on, and a lambda passed to a call
// that may not run it, `forEach`, or one that can complete ends nothing.
fun guardOnly(c: Boolean): Int { if (c) TODO() }
                                            // ^ K20001 one-branch-diverges
fun perElement(xs: List<Int>): Int { xs.forEach { return it } }
                                                           // ^ K20001 lambda-not-run-in-place
fun sometimes(c: Boolean): Int { c.let { if (it) return 1 } }
                                                         // ^ K20001 in-place-lambda-completes
