//! varies: references before and after a nested shadowing declaration, writes, and selected receivers
//! tests: J24013 constructor-reads-a-static-field
//! verdict: javac 27.0.1.1 reject h=a0efbedd93c46dc7 compiler.err.illegal.enum.static.ref@11:22 compiler.err.illegal.enum.static.ref@13:21 compiler.err.illegal.enum.static.ref@14:9 compiler.err.illegal.enum.static.ref@15:21 compiler.err.illegal.enum.static.ref@16:23 compiler.err.illegal.enum.static.ref@17:17 compiler.err.illegal.enum.static.ref@17:22
// A shadowing local is in scope only inside its block.
enum Sample {
    ;
    static int value;
    static Sample other;
    static final int LIMIT = 1;
    Sample() {
        int before = value; //~ J24013
        { int value = 0; int local = value; }
        int after = value; //~ J24013
        value = 2; //~ J24013
        int x = this.value; //~ J24013
        int y = Sample.value; //~ J24013
        int z = other.value;
//              ^ J24013
//                   ^ J24013
        int c = LIMIT;
    }
}
