//! verdict: javac 27.0.1.1 reject h=76f596dcd83e213a compiler.err.doesnt.exist@2:47
class C { Object m() { Object x = nowhere.util.Helper.CONST; return x; } }
                               // ^^^^^^^ J06001 leading-segment-neither-type-nor-package
