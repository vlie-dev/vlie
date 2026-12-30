//! tests: J06007 type-without-a-platform-library
//! workspace-classpath: no-jdk
//! compilation: J33062
//! verdict: javac 27.0.1.1 reject h=5dffb7cdce3bbeaa compiler.err.already.defined(-,kindname.variable)@7:50
// Without a platform library, a JDK type is unresolved where it is used.
// The second field of the name is an error with a platform too.
class MissingPlatformLibrary { int value; String value; }
//                                        ^ J06007
//                                               ^ J05006
