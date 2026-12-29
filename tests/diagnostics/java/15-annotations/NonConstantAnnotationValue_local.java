//! tests: J15028 local-or-parameter-in-body
//! verdict: javac 27.0.1.1 reject h=71a74c764a99b57b compiler.err.attribute.value.must.be.constant@15:12 compiler.err.attribute.value.must.be.constant@17:12 compiler.err.attribute.value.must.be.constant@19:12 compiler.err.attribute.value.must.be.constant@21:18
@interface A {
    int value();
}

@interface S {
    String value();
}

class Locals {
    void m(int param) {
        int count = 2;
        String name = "n";
        @A(count) int x;
//         ^^^^^ J15028 local-or-parameter-in-body
        @A(param) int y;
//         ^^^^^ J15028 local-or-parameter-in-body
        @S(name) int z;
//         ^^^^ J15028 local-or-parameter-in-body
        @A(count + 1) int w;
//         ^^^^^^^^^ J15028 local-or-parameter-in-body
    }
}
