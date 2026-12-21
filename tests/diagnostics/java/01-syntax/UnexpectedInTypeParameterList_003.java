//! verdict: javac 25.0.5 reject h=9adc2590fa447819 compiler.err.expected@2:15
interface Bar<456> { }
           // ^^^ J01061 number-as-first-type-parameter
