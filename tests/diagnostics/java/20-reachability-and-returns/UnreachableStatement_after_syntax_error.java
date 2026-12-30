//! tests: J20001 statement-after-return
//! varies: the `return` lacks its semicolon
//! verdict: javac 27.0.1.1 reject h=569aa85eec4ed1c4 compiler.err.expected@6:17 compiler.err.unreachable.stmt@8:13
class T {
    int f() {
        return 1
//              ^ J01001 next-token-on-a-later-line
        int x = 2;
//          ^ J20001 statement-after-return
    }
}
