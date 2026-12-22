class A {
    void f() {
        int   a=1;
        «int   b=2+3;»
        int   c=4;
        // leading comment
        «int   d=5+6;» // trailing comment
        int   e=7+«8»; // end
        «foo( a,b );»
    }
    int   x=1;
    «int   y=2;»
}
