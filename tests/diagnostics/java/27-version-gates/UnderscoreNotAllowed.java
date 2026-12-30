//! verdict: javac 27.0.1.1 reject h=64dfcb381f969189 compiler.err.use.of.underscore.not.allowed.non.variable@2:15
class T { int _; }
//            ^ J27012 underscore-field
