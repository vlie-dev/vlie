//! tests: K06011 package-extension-that-does-not-fit-leaves-default-import
//! verdict: kotlinc 2.4.20 accept h=b38c1c6ec902e973
//! expect: none
// ===== file: p/Lock.kt =====
// MODULE: app ->
// The package's own extension takes one argument, so a call with two that the
// dispatch or extension receiver would pass it to falls through to
// `kotlin.synchronized`, a default import.
package p

fun <T> Lock.synchronized(block: () -> T): T = run(block)
// ===== file: p/LockImpl.kt =====
// MODULE: app ->
package p

class Lock {
    fun <T> run(block: () -> T): T = synchronized(this, block)
}

fun <T> Lock.locked(block: () -> T): T = synchronized(this, block)

fun <T> Lock.held(block: () -> T): T = synchronized(block)
