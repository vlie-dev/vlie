//! verdict: javac 27.0.1.1 reject h=d02d6b0cfb8d0a02 compiler.err.cyclic.inheritance@2:1
interface I extends J {} interface J extends I {}
//~^ J13001
