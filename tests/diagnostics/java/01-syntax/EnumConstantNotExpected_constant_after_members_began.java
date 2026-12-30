//! tests: J01100 constant-after-members-began
//! verdict: javac 27.0.1.1 reject h=09688afd86c5f140 compiler.err.enum.constant.not.expected@5:5
enum Colors {
    ;
    RED;
//  ^^^ J01100 constant-after-members-began
}
