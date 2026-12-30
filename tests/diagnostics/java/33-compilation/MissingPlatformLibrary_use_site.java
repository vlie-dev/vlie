//! tests: J06007 type-without-a-platform-library
//! workspace-classpath: no-jdk
//! compilation: J33062
//! verdict: javac 27.0.1.1 reject h=4d6999db11d11cdc compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@7:47
// Without a platform library, a JDK type is unresolved where it is used.
// The initializer holds an error with a platform too.
class MissingPlatformLibrary { String value = missing; }
//                             ^ J06007
//                                            ^ J06004
