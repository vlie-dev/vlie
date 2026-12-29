//! verdict: javac 27.0.1.1 reject h=3d39f2085e198ddc compiler.err.wrong.number.type.args@2:31
class Box<T> { } class T { Box<String, Integer> b; }
                        // ^^^^^^^^^^^^^^^^^^^^ J09004 too-many
