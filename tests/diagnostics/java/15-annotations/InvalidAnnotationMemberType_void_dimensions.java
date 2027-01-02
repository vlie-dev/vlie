//! verdict: javac 27.0.1.1 reject h=d9d37d1e5951c3fc compiler.err.invalid.annotation.member.type@3:5 compiler.err.invalid.annotation.member.type@5:14 compiler.err.invalid.annotation.member.type@6:17
@interface A {
    void none(); //~ J15014 void-element
    int one()[];
    int two()[][]; //~ J15014 two-dimensional-array-element
    int[] both()[]; //~ J15014 two-dimensional-array-element
}
