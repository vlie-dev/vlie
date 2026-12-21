//! verdict: javac 25.0.5 reject h=b4052ccdb95653b9 compiler.err.doesnt.exist@2:49
class C { Object f() { return org.bogus.deep.pkg.Thing.value; } }
                               // ^^^^^ J06001 segment-after-existing-package
