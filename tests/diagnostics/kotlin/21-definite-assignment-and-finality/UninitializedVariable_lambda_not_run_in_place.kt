// A lambda that may not run, or that can complete without assigning, leaves
// the local unassigned.
fun maybe(c: Boolean): Int { val v: Int; run { if (c) v = 2 }; return v }
                                                                   // ^ K21001 assigned-on-one-path
fun perElement(xs: List<Int>): Int { var v: Int; xs.forEach { v = it }; return v }
                                                                            // ^ K21001 lambda-not-run-in-place
