//! verdict: javac 25.0.5 reject h=e1e873959895249c compiler.err.doesnt.exist@2:41
class C { Object m() { return com.nosuch.Pkg.field; } }
                               // ^^^^^^ J06001 segment-after-existing-package
