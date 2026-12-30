// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

@file:OptIn(org.jetbrains.kotlin.compiler.plugin.ExperimentalCompilerApi::class,
    org.jetbrains.kotlin.fir.symbols.SymbolInternals::class,
    org.jetbrains.kotlin.fir.expressions.UnresolvedExpressionTypeAccess::class)

package vlie.types

import com.intellij.lang.LighterASTNode
import java.io.File
import org.jetbrains.kotlin.KtRealSourceElementKind
import org.jetbrains.kotlin.KtSourceElement
import org.jetbrains.kotlin.KtSourceFileLinesMapping
import org.jetbrains.kotlin.compiler.plugin.AbstractCliOption
import org.jetbrains.kotlin.compiler.plugin.CliOption
import org.jetbrains.kotlin.compiler.plugin.CommandLineProcessor
import org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar
import org.jetbrains.kotlin.config.CompilerConfiguration
import org.jetbrains.kotlin.config.CompilerConfigurationKey
import org.jetbrains.kotlin.descriptors.ClassKind
import org.jetbrains.kotlin.fir.FirElement
import org.jetbrains.kotlin.fir.FirSession
import org.jetbrains.kotlin.fir.declarations.*
import org.jetbrains.kotlin.fir.expressions.*
import org.jetbrains.kotlin.fir.expressions.impl.FirResolvedArgumentList
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrar
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrarAdapter
import org.jetbrains.kotlin.fir.references.FirResolvedNamedReference
import org.jetbrains.kotlin.fir.resolve.fullyExpandedType
import org.jetbrains.kotlin.fir.resolve.substitution.substitutorByMap
import org.jetbrains.kotlin.fir.resolve.toSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirAnonymousObjectSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirFunctionSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirRegularClassSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirTypeParameterSymbol
import org.jetbrains.kotlin.fir.types.*
import org.jetbrains.kotlin.fir.visitors.FirDefaultVisitorVoid
import org.jetbrains.kotlin.lexer.KtTokens
import org.jetbrains.kotlin.util.getChildren

private val outputKey = CompilerConfigurationKey.create<String>("Vlie type record output")

/** A separate output file avoids mixing attribution with diagnostic output. */
class TypesCommandLineProcessor : CommandLineProcessor {
    override val pluginId = "vlie.types"
    override val pluginOptions = listOf(CliOption("output", "path", "Inferred type output", true, false))
    override fun processOption(option: AbstractCliOption, value: String, configuration: CompilerConfiguration) {
        require(option.optionName == "output")
        configuration.put(outputKey, value)
    }
}

internal fun CompilerPluginRegistrar.ExtensionStorage.registerTypes(configuration: CompilerConfiguration) {
    val output = configuration.get(outputKey) ?: error("Missing Vlie type record output")
    FirExtensionRegistrarAdapter.registerExtension(TypesFirRegistrar(File(output)))
}

private class TypesFirRegistrar(private val output: File) : FirExtensionRegistrar() {
    override fun ExtensionRegistrarContext.configurePlugin() {
        +{ session: FirSession -> TypesCheckers(session, output) }
    }
}

internal fun collectFile(declaration: FirFile, session: FirSession, output: File) {
    val path = declaration.sourceFile?.path ?: return
    val collector = FileCollector(session, File(path).absolutePath, declaration.sourceFileLinesMapping)
    declaration.accept(collector)
    // The checker may run for several files concurrently. Keep each file's
    // complete set of rows together.
    synchronized(output) { output.appendText(collector.rows()) }
}

// K2 moved a few attributed values between FIR classes in patch releases.
// The getters read the same compiler-owned value across the pinned versions.
private val lowerOnCapturedType by lazy {
    ConeCapturedType::class.java.methods.firstOrNull { it.name == "getLowerType" && it.parameterCount == 0 }
}
private val lowerOnConstructor by lazy { ConeCapturedTypeConstructor::class.java.getMethod("getLowerType") }
private fun capturedLowerType(type: ConeCapturedType): ConeKotlinType? {
    val getter = lowerOnCapturedType
    return if (getter != null) getter.invoke(type) as ConeKotlinType?
    else lowerOnConstructor.invoke(type.constructor) as ConeKotlinType?
}

private val qualifierObjectGetter by lazy {
    val qualifier = FirResolvedQualifier::class.java
    qualifier.methods.firstOrNull { it.name == "getAccessedObjectSymbol" && it.parameterCount == 0 }
        ?: qualifier.getMethod("getSymbol")
}
private fun isObjectQualifier(qualifier: FirResolvedQualifier): Boolean =
    (qualifierObjectGetter.invoke(qualifier) as? FirRegularClassSymbol)?.classKind == ClassKind.OBJECT

private fun quoted(value: String): String = buildString {
    append('"')
    for (c in value) when (c) {
        '"' -> append("\\\"")
        '\\' -> append("\\\\")
        '\n' -> append("\\n")
        '\r' -> append("\\r")
        '\t' -> append("\\t")
        else -> if (c.code < 32) append("\\u%04x".format(c.code)) else append(c)
    }
    append('"')
}

private fun jsonList(values: Iterable<String>): String = values.joinToString(",", "[", "]")
private fun jsonObject(vararg fields: Pair<String, String>): String =
    fields.joinToString(",", "{", "}") { (key, value) -> "${quoted(key)}:$value" }

/** Serialize Cone types structurally, without relying on diagnostic renderers. */
private class TypeEncoder(private val session: FirSession) {
    private val error = jsonObject("kind" to quoted("error"), "nullability" to quoted("unknown"))
    private val any = jsonObject("kind" to quoted("nominal"), "name" to quoted("kotlin.Any"),
        "nullability" to quoted("nullable"), "arguments" to "[]")
    private val visiting = java.util.IdentityHashMap<ConeKotlinType, Boolean>()

    fun type(ty: ConeKotlinType?): String {
        if (ty == null) return error
        if (visiting.put(ty, true) != null) return jsonObject("kind" to quoted("capture_ref"))
        try {
            return encode(ty)
        } finally {
            visiting.remove(ty)
        }
    }

    private fun encode(ty: ConeKotlinType): String {
        val nullable = quoted(when {
            ty.isMarkedNullable -> "nullable"
            ty is ConeTypeParameterType -> "unknown"
            else -> "not_null"
        })
        fun kind(name: String, vararg fields: Pair<String, String>) =
            jsonObject("kind" to quoted(name), "nullability" to nullable, *fields)
        return when (ty) {
            is ConeErrorType -> error
            is ConeFlexibleType -> jsonObject("kind" to quoted("flexible"),
                "lower" to type(ty.lowerBound), "upper" to type(ty.upperBound), "nullability" to quoted("unknown"))
            is ConeDefinitelyNotNullType -> {
                // T & Any (and a captured T & Any) retains the original
                // constraint and its additional non-null upper bound.
                kind("intersection", "types" to jsonList(listOf(type(ty.original),
                    jsonObject("kind" to quoted("nominal"), "name" to quoted("kotlin.Any"),
                        "nullability" to quoted("not_null"), "arguments" to "[]"))))
            }
            is ConeIntersectionType -> kind("intersection", "types" to jsonList(ty.intersectedTypes.map(::type)))
            is ConeCapturedType -> {
                val bounds = ty.constructor.supertypes.orEmpty().map(::type)
                val upper = when (bounds.size) {
                    0 -> any
                    1 -> bounds.single()
                    else -> kind("intersection", "types" to jsonList(bounds))
                }
                val lower = capturedLowerType(ty)
                if (lower == null) kind("captured", "upper" to upper)
                else kind("captured", "upper" to upper, "lower" to type(lower))
            }
            is ConeTypeParameterType -> kind("type_parameter", "name" to quoted(ty.lookupTag.name.asString()))
            is ConeClassLikeType -> {
                val expanded = ty.fullyExpandedType(session)
                if (expanded != ty) return type(expanded)
                val name = ty.lookupTag.classId.asSingleFqName().asString()
                if (name == "kotlin.Nothing") return kind("bottom")
                val symbol = ty.lookupTag.toSymbol(session)
                if (symbol is FirAnonymousObjectSymbol) {
                    return kind("anonymous", "types" to jsonList(symbol.resolvedSuperTypes.map(::type)))
                }
                val args = ty.typeArguments
                if (name.matches(Regex("kotlin\\.(?:coroutines\\.)?(?:Suspend)?Function\\d+")) && args.isNotEmpty()) {
                    val receiver = if (ty.isExtensionFunctionType) args.first().type else null
                    val parameters = args.drop(if (receiver != null) 1 else 0).dropLast(1).map { type(it.type) }
                    return function(parameters, type(args.last().type), receiver?.let(::type), name.contains("SuspendFunction"),
                        nullable)
                }
                kind("nominal", "name" to quoted(name), "arguments" to jsonList(args.map { projection ->
                    val variance = when (projection.kind) {
                        ProjectionKind.INVARIANT -> "invariant"
                        ProjectionKind.IN -> "in"
                        ProjectionKind.OUT -> "out"
                        ProjectionKind.STAR -> "star"
                    }
                    if (projection.kind == ProjectionKind.STAR) jsonObject("variance" to quoted(variance))
                    else jsonObject("variance" to quoted(variance), "type" to type(projection.type))
                }))
            }
            else -> {
                // Rich-error unions are present in 2.5 but not 2.4. The
                // otherwise shared plugin reads their actual FIR components
                // via the compiler API when that class exists.
                if (ty.javaClass.name == "org.jetbrains.kotlin.fir.types.ConeUnionType") {
                    val primary = ty.javaClass.getMethod("getPrimaryType").invoke(ty) as ConeKotlinType
                    val alternatives = ty.javaClass.getMethod("getRichErrorTypes").invoke(ty) as List<*>
                    kind("union", "types" to jsonList((listOf(primary) + alternatives.filterIsInstance<ConeKotlinType>()).map(::type)))
                } else error
            }
        }
    }

    fun function(parameters: List<String>, result: String, receiver: String?, suspend: Boolean,
        nullable: String = quoted("not_null")): String {
        val fields = mutableListOf("kind" to quoted("function"), "parameters" to jsonList(parameters),
            "result" to result, "nullability" to nullable, "suspend" to suspend.toString())
        if (receiver != null) fields.add("receiver" to receiver)
        return jsonObject(*fields.toTypedArray())
    }
}

/** Read the resolved FIR file in the checker phase, which also runs on files
 * rejected by semantic diagnostics. Every entry refers to actual source. */
private class FileCollector(
    private val session: FirSession,
    private val path: String,
    private val lines: KtSourceFileLinesMapping?,
) : FirDefaultVisitorVoid() {
    private data class Key(val start: Int, val end: Int, val role: String)
    private data class Value(val priority: Int, val type: String)
    private val records = mutableMapOf<Key, MutableSet<Value>>()
    private val encoder = TypeEncoder(session)

    private fun add(source: KtSourceElement?, role: String, type: String, priority: Int = 0, block: Boolean = false) {
        if (source == null || source.kind != KtRealSourceElementKind || source.endOffset <= source.startOffset) return
        val end = if (block) blockEnd(source) else source.endOffset
        addRange(source.startOffset, end, role, type, priority)
    }

    private fun blockEnd(source: KtSourceElement): Int {
        // A light-tree block may own trailing trivia past its last source
        // statement. Compare the significant range without consuming trivia.
        val root = source.lighterASTNode
        fun lastToken(node: LighterASTNode): Int? {
            if (KtTokens.WHITE_SPACE_OR_COMMENT_BIT_SET.contains(node.tokenType)) return null
            val children = node.getChildren(source.treeStructure)
            if (children.isEmpty()) return node.endOffset
            return children.reversed().firstNotNullOfOrNull(::lastToken)
        }
        val last = lastToken(root) ?: return source.endOffset
        return (source.startOffset + last - root.startOffset).coerceIn(source.startOffset, source.endOffset)
    }

    private fun declaration(source: KtSourceElement?, type: String) {
        if (source == null || source.kind != KtRealSourceElementKind) return
        val node = source.lighterASTNode
        val name = node.getChildren(source.treeStructure).firstOrNull { it.tokenType == KtTokens.IDENTIFIER }
        if (name != null) {
            // Light-tree node positions are relative to its parser root. Use
            // the offset of the FIR source to translate them to the file.
            addRange(source.startOffset + name.startOffset - node.startOffset,
                source.startOffset + name.endOffset - node.startOffset, "declaration", type, 0)
        }
    }

    private fun addRange(start: Int, end: Int, role: String, type: String, priority: Int) {
        if (end <= start) return
        val key = Key(start, end, role)
        val entries = records.getOrPut(key) { linkedSetOf() }
        if ((entries.firstOrNull()?.priority ?: priority) > priority) return
        if ((entries.firstOrNull()?.priority ?: priority) < priority) entries.clear()
        entries.add(Value(priority, type))
    }

    override fun visitElement(element: FirElement) {
        when (element) {
            is FirVariableAssignment -> {
                val expected = element.lValue.coneTypeOrNull
                if (expected != null) {
                    add(valueSource(element.rValue), "expected", encoder.type(expected))
                }
            }
            is FirSmartCastExpression -> {
                val original = element.originalExpression
                if (element.isStable) add(original.source, "expression", encoder.type(element.coneTypeOrNull), 2)
            }
            is FirExpression -> {
                val nonValueQualifier = element is FirResolvedQualifier &&
                    !element.resolvedToCompanionObject && !isObjectQualifier(element)
                if (!nonValueQualifier && element !is FirWrappedArgumentExpression) {
                    add(element.source, "expression", encoder.type(element.coneTypeOrNull), block = element is FirBlock)
                }
                if (element is FirFunctionCall) call(element)
                if (element is FirReturnExpression) {
                    val target = element.target.labeledElement
                    val ownType = target.returnTypeRef
                    val ref = if (ownType.source?.kind != KtRealSourceElementKind &&
                        target is FirPropertyAccessor && target.isGetter) {
                        target.propertySymbol.fir.returnTypeRef
                    } else ownType
                    // An explicit return type supplies the expected result;
                    // a getter can inherit that type from its property.
                    if (ref.source?.kind == KtRealSourceElementKind) {
                        add(valueSource(element.result), "expected", encoder.type(ref.coneTypeOrNull))
                    }
                }
            }
            is FirCallableDeclaration -> {
                val ref = element.returnTypeRef
                if (ref.source?.kind != KtRealSourceElementKind) {
                    declaration(element.source, encoder.type(ref.coneTypeOrNull))
                }
                if (element is FirVariable) {
                    val expected = ref.coneTypeOrNull
                    if (ref.source?.kind == KtRealSourceElementKind && expected != null) {
                        add(element.initializer?.let(::valueSource), "expected", encoder.type(expected))
                    }
                }
            }
        }
        element.acceptChildren(this)
    }

    private fun valueSource(expression: FirExpression): KtSourceElement? = when (expression) {
        is FirSmartCastExpression -> valueSource(expression.originalExpression)
        is FirWrappedArgumentExpression -> valueSource(expression.expression)
        else -> expression.source
    }

    private fun call(call: FirFunctionCall) {
        val symbol = (call.calleeReference as? FirResolvedNamedReference)?.resolvedSymbol as? FirFunctionSymbol<*> ?: return
        val arguments = call.typeArguments.mapNotNull { (it as? FirTypeProjectionWithVariance)?.typeRef?.coneTypeOrNull }
        if (arguments.isNotEmpty()) {
            add(call.source, "type_arguments", jsonObject("kind" to quoted("tuple"), "types" to jsonList(arguments.map(encoder::type))))
        }
        val types = mutableMapOf<FirTypeParameterSymbol, ConeKotlinType>()
        val receiverType = call.dispatchReceiver?.coneTypeOrNull?.fullyExpandedType(session) as? ConeClassLikeType
        val receiverClass = receiverType?.lookupTag?.toSymbol(session) as? FirRegularClassSymbol
        if (receiverClass != null) {
            receiverClass.typeParameterSymbols.zip(receiverType.typeArguments).forEach { (parameter, projection) ->
                projection.type?.let { types[parameter] = it }
            }
        }
        types.putAll(symbol.typeParameterSymbols.zip(arguments))
        val substitutor = substitutorByMap(types, session)
        fun substitute(ty: ConeKotlinType): String = encoder.type(substitutor.substituteOrSelf(ty))
        add(call.source, "signature", encoder.function(symbol.valueParameterSymbols.map { substitute(it.resolvedReturnType) },
            encoder.type(call.coneTypeOrNull), symbol.resolvedReceiverTypeRef?.coneType?.let(::substitute), symbol.resolvedStatus.isSuspend, quoted("unknown")))
        val resolved = call.argumentList as? FirResolvedArgumentList
        resolved?.mapping?.forEach { (argument, parameter) ->
            val type = parameter.returnTypeRef.coneTypeOrNull ?: return@forEach
            if (argument is FirVarargArgumentsExpression) {
                val elementType = argument.coneElementTypeOrNull ?: return@forEach
                for (value in argument.arguments) {
                    add(valueSource(value), "expected", substitute(if (value is FirSpreadArgumentExpression) type else elementType))
                }
            } else {
                add(valueSource(argument), "expected", substitute(type))
            }
        }
    }

    private fun position(offset: Int): String? {
        val (line, column) = lines?.getLineAndColumnByOffset(offset) ?: return null
        if (line < 0 || column < 0) return null
        return jsonObject("line" to (line + 1).toString(), "column" to (column + 1).toString())
    }

    fun rows(): String = buildString {
        for ((key, entries) in records.entries.sortedWith(compareBy({ it.key.start }, { it.key.end }, { it.key.role }))) {
            for (entry in entries.sortedBy { it.type }) {
                val fields = mutableListOf("path" to quoted(path), "start" to key.start.toString(),
                    "end" to key.end.toString(), "role" to quoted(key.role), "type" to entry.type)
                position(key.start)?.let { fields.add("start_position" to it) }
                position(key.end)?.let { fields.add("end_position" to it) }
                append("VLIE_TYPE\t").append(jsonObject(*fields.toTypedArray())).append('\n')
            }
        }
    }
}
