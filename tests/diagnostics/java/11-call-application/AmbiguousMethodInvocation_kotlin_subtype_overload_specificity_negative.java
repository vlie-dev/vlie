//! expect: none
//! kotlin-module-name: klib
//! verdict: javac 27.0.1.1 accept h=9418a2a75b2487d5
// ===== file: klib/Overloads.kt =====
package klib

interface Call {
    fun interface Factory {
        fun newCall(): Call
    }
}

open class Client : Call.Factory {
    override fun newCall(): Call = throw UnsupportedOperationException()
}

interface EventSource {
    interface Factory
}

object EventSources {
    @Deprecated(
        message = "required for binary-compatibility!",
        level = DeprecationLevel.HIDDEN,
    )
    @JvmStatic
    fun createFactory(client: Client): EventSource.Factory =
        throw UnsupportedOperationException()

    @JvmStatic
    fun createFactory(callFactory: Call.Factory): EventSource.Factory =
        throw UnsupportedOperationException()

    @JvmStatic
    fun pick(client: Client): String = "client"

    @JvmStatic
    fun pick(callFactory: Call.Factory): Int = 0
}
// ===== file: Use.java =====
import klib.Call;
import klib.Client;
import klib.EventSource;
import klib.EventSources;

class Use {
    EventSource.Factory factory(Client client) {
        return EventSources.createFactory(client);
    }

    String subtypeWins(Client client) {
        return EventSources.pick(client);
    }

    int supertypeMatches(Call.Factory factory) {
        return EventSources.pick(factory);
    }
}
