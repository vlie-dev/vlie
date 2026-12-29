class C {
    val x = 1 //~ K05001 duplicate-member-property
    val x = 2
     // ^ K05001 duplicate-member-property
}
