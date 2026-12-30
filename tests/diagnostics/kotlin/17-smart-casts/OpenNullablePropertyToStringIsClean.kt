//! tests: K17004 open-nullable-property-to-string
//! verdict: kotlinc 2.4.20 accept h=5fcd28a544328bc5
//! expect: none
interface Message
interface Routed : Message { val template: String? }
class Transaction(val request: Message)
fun route(tx: Transaction): String =
    if (tx.request is Routed && tx.request.template != null) {
        tx.request.template.toString()
    } else ""
fun direct(message: Routed): String =
    if (message.template != null) message.template.toString() else ""
