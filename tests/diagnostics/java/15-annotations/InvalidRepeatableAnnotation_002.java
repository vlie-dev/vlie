//! verdict: javac 25.0.5 reject h=914bf88d0d359ee9 compiler.err.duplicate.annotation.missing.container@3:17
@interface Mark {}
class C { @Mark @Mark int f; }
             // ^^^^^ J15006 repeat-on-field
