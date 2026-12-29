//! verdict: javac 27.0.1.1 reject h=2c9940124776c00b compiler.err.wrong.number.type.args@2:35
class Pair<A, B> {} class T { Pair<String> p; }
                           // ^^^^^^^^^^^^ J09004 too-few
