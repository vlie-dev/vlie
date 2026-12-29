//! tests: J33017 add-modules-and-limit-modules-bad-names
//! options: --add-modules Bad!Name --limit-modules java.base,class
//! compilation: J33017 J33017
//! verdict: javac 27.0.1.1 reject h=c17fb1d018845a2d compiler.err.bad.name.for.option@0:0 compiler.err.bad.name.for.option@0:0
class BadModuleNames {
}
