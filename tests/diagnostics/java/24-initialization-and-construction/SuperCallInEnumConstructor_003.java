//! verdict: javac 25.0.5 reject h=cd0f2f2ab03d92f1 compiler.err.call.to.super.not.allowed.in.enum.ctor@2:28
enum Dir { N; Dir(int x) { super(); } Dir() { this(0); } }
                        // ^^^^^^^ J24005 explicit-super-call
