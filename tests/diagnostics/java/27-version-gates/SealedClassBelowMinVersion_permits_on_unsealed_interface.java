//! release: 16
//! verdict: javac 27.0.1.1 reject h=64b07b1b3e947e1a compiler.err.expected@3:16
interface Shape permits Circle {}
//              ^ J01021 permits-without-a-sealing-modifier-below-release-17
final class Circle implements Shape {}
