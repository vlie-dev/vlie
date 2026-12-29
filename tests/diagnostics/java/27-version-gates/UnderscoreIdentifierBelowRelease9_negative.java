//! tests: J27017 underscore-inside-a-name
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 accept h=a37cd75e9f6e2188 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0
class Underscores {
    int _a = 1;
    int b_ = 2;
    int __ = 3;
}
