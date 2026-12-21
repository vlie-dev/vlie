//! verdict: javac 25.0.5 reject h=404babd0886177c5 compiler.err.wrong.number.type.args@2:42
class Triple<A, B, C> {} class T { Triple<String, Integer> t; }
                                // ^^^^^^^^^^^^^^^^^^^^^^^ J09004 too-few
