//! verdict: javac 27.0.1.1 reject h=923c5203cea76427 compiler.err.expected@2:11 compiler.err.enum.constant.expected@2:12 compiler.err.cant.resolve(-,kindname.class)@2:27 compiler.err.expected@2:30 compiler.err.expected@2:43 compiler.err.premature.eof@2:45
enum Color extends Base { RED, GREEN, BLUE }
        // ^^^^^^^^^^^^ J14001 extends-undeclared-name
