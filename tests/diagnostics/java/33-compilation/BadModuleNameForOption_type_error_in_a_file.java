//! tests: J33017 bad-module-name-with-a-type-error
//! options: --add-modules Bad!Name
//! compilation: J33017
//! verdict: javac 27.0.1.1 reject h=9b06f8484d466f20 compiler.err.bad.name.for.option@0:0
// javac stops at the option and reads no file, and Vlie still analyzes it.
class BadModuleNameWithTypeError {
    int x = "s";
//~^ J08001
}
