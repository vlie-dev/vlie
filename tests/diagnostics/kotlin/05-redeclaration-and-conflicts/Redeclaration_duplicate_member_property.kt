//! verdict: kotlinc 2.4.20 reject h=8ba1cf09e1dd8df3 REDECLARATION@3:9 REDECLARATION@4:9
class C {
    val x = 1 //~ K05001 duplicate-member-property
    val x = 2
     // ^ K05001 duplicate-member-property
}
