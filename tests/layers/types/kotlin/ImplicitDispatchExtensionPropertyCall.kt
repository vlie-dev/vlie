// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Action
operator fun Action.invoke(): String = ""
interface Subject
interface Dispatcher {
    val Subject.action: Action
}
interface NearDispatcher {
    val Subject.action: () -> Int
}

fun use(dispatcher: Dispatcher, nearer: NearDispatcher, subject: Subject) = with(dispatcher) {
    subject.action()
    with(subject) { action() }
    with(nearer) {
        subject.action()
        with(subject) { action() }
    }
}

fun local(dispatcher: Dispatcher, subject: Subject) = with(dispatcher) {
    fun Subject.action(): Int = 1
    subject.action()
}

interface IncompatibleDispatcher {
    val String.action: () -> Int
}

fun fallback(dispatcher: Dispatcher, incompatible: IncompatibleDispatcher, subject: Subject) = with(dispatcher) {
    with(incompatible) {
        with(subject) { action() }
    }
}
