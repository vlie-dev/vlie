//! tests: J01094 underscore-identifier-at-release-8
//! tests: J01106 underscore-array-identifier-at-release-8
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 accept h=bd3556ab55fee446 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.underscore.as.identifier@7:32 compiler.warn.underscore.as.identifier@8:29
class Legacy {
    void uninitialized() { int _; } //~ J27017
    void brackets() { int[] _[] = new int[1][1]; } //~ J27017
}
