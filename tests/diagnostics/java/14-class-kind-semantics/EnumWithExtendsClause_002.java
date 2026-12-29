//! verdict: javac 27.0.1.1 reject h=4f99c29f51f15d51 compiler.err.expected@2:12 compiler.err.enum.constant.expected@2:13 compiler.err.cant.resolve(-,kindname.class)@2:30 compiler.err.expected@2:37 compiler.err.expected@2:51 compiler.err.premature.eof@2:53
enum Planet extends Object { MERCURY, VENUS, EARTH }
         // ^^^^^^^^^^^^^^ J14001 extends-class
