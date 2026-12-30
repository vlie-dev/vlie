//! verdict: javac 27.0.1.1 reject h=bd24ca44827285bb compiler.err.restricted.type.not.allowed@2:7 compiler.err.restricted.type.not.allowed@4:22
class var {}
//~^ J01087 class-named-var
class /* the name */ permits {}
//~^ J01087 class-named-var
