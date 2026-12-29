//! tests: J20002 initializer-after-failed-parse
//! verdict: javac 27.0.1.1 reject h=692d306ee608e923 compiler.err.illegal.start.of.expr@4:21
class Broken {
    { while (true ==) { } }
    //~^ J01008
}
