//! verdict: javac 27.0.1.1 reject h=68fa15bf0dbbd711 compiler.err.varargs.must.be.last@2:19
record Bad(int... a, int b) {}
        // ^^^^^^^^ J02004 fixed-after-vararg-in-record
