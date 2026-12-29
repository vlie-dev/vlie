//! tests: J01025 interface-field-without-initializer
//! verdict: javac 27.0.1.1 reject h=932e3217ae4808fc compiler.err.expected@4:10 compiler.err.expected@6:10 compiler.err.expected@8:15 compiler.err.expected@13:10
interface J {
    int x;
    //~^ J01025 interface-field-without-initializer
    int y, z = 1;
    //~^ J01025 interface-field-without-initializer
    int[] a [];
    //~^ J01025 interface-field-without-initializer
}

@interface A {
    int v;
    //~^ J01025 interface-field-without-initializer
}
