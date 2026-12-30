//! release: 16
//! verdict: javac 27.0.1.1 reject h=fb6bdb35ae4bf571 compiler.err.expected@3:12
class Shape permits Circle {}
//          ^ J01021 permits-without-a-sealing-modifier-below-release-17
final class Circle extends Shape {}
