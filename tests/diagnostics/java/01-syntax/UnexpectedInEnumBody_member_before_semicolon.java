//! tests: J01038 member-before-semicolon
//! verdict: javac 25.0.5 reject h=eb1a3beaee4ea69e compiler.err.enum.constant.expected@5:5
enum Shapes {
    SQUARE,
    void draw() {}
//  ^^^^ J01038 member-before-semicolon
    ;
}
