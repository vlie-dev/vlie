//! verdict: javac 25.0.5 reject h=9aefdd671199e038 compiler.err.generic.throwable@2:30
class MyThrowable<T> extends Throwable {}
                          // ^^^^^^^^^ J09007 direct-throwable
