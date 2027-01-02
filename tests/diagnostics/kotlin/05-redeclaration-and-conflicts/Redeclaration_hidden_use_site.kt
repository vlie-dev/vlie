//! verdict: kotlinc 2.5.0 reject h=134222f703cb556e REDECLARATION@4:5 REDECLARATION@6:5 REDECLARATION@10:5 REDECLARATION@12:5
//! tests: K05001 hidden-use-site
@property:Deprecated("", level = DeprecationLevel.HIDDEN)
val ofProperty = 1
 // ^^^^^^^^^^ K05001
val ofProperty = 2
 // ^^^^^^^^^^ K05001

@get:Deprecated("", level = DeprecationLevel.HIDDEN)
val ofGetter = 1
 // ^^^^^^^^ K05001
val ofGetter = 2
 // ^^^^^^^^ K05001
