//! cst: full
// multiplicative binds tighter than additive.
val e1 = 1 + 2 * 3
val e2 = 1 * 2 + 3

// binary operators are left associative.
val e3 = 1 - 2 - 3
val e4 = a / b * c

// range is below additive.
val e5 = a..b + c
val e6 = a + b..c

// infix call is below range and above elvis.
val e7 = a shl b..c
val e8 = a ?: b shl c

// elvis is below infix and above named checks.
val e9 = a in b ?: c

// comparison is below named checks.
val e10 = a < b in c

// equality is below comparison.
val e11 = a == b < c
val e12 = a < b == c

// conjunction binds tighter than disjunction.
val e13 = a || b && c
val e14 = a && b == c
val e15 = a == b && c
val e16 = a && b || c

// unary binds tighter than binary.
val e17 = -a * b
val e18 = !a && b
val e19 = -a as Int

// postfix binds tighter than prefix.
val e20 = -a++
val e21 = a++ * b

// is checks sit between elvis and equality.
val e22 = a ?: b is C
val e23 = a is C == b
val e24 = a !is C && b

// elvis infix and range chains group to the left.
val e25 = a ?: b ?: c
val e26 = a shl b shr c
val e27 = a..b..c

// assignment is below every binary operator.
fun s28() { a = b || c }
fun s29() { a += b ?: c }

// as binds tighter than multiplicative.
val e30 = a * b as Int
