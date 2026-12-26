#:package Mono.Cecil@0.11.6
#:property ManagePackageVersionsCentrally=false
#:property TreatWarningsAsErrors=false
#:property PublishAot=false

// Usage: patch-xaml-compiler <XamlCompiler.exe> <output>
//
// The XAML compiler reads assemblies through a COM component of the .NET Framework that Wine's
// Mono lacks. The coreclr.dll of .NET exports it as well.

using Mono.Cecil;
using Mono.Cecil.Cil;

var module = ModuleDefinition.ReadModule(args[0]);
var dispenser = module.GetType("System.Reflection.Adds.MetadataDispenser");
var shim = dispenser.Methods.Single(method => method.Name == "GetDispenserShim");
var guid = module.ImportReference(typeof(Guid));
guid.Scope = module.TypeSystem.CoreLibrary;

var library = new ModuleReference("coreclr.dll");
module.ModuleReferences.Add(library);
var export = new MethodDefinition(
    "MetaDataGetDispenser",
    MethodAttributes.Private | MethodAttributes.Static | MethodAttributes.PInvokeImpl | MethodAttributes.HideBySig,
    module.TypeSystem.Int32)
{
    IsPreserveSig = true,
    PInvokeInfo = new PInvokeInfo(
        PInvokeAttributes.NoMangle | PInvokeAttributes.CallConvWinapi, "MetaDataGetDispenser", library),
};
export.Parameters.Add(new ParameterDefinition(new ByReferenceType(guid)));
export.Parameters.Add(new ParameterDefinition(new ByReferenceType(guid)));
export.Parameters.Add(new ParameterDefinition(new ByReferenceType(module.TypeSystem.IntPtr)));
dispenser.Methods.Add(export);

// The old body pushes both identifiers and calls GetRuntimeInterfaceAsObject(classId, interfaceId).
var body = shim.Body;
var call = body.Instructions.Single(
    instruction => instruction.Operand is MethodReference { Name: "GetRuntimeInterfaceAsObject" });
var marshal = new TypeReference(
    "System.Runtime.InteropServices", "Marshal", module, module.TypeSystem.CoreLibrary);
var throwIfFailed = new MethodReference("ThrowExceptionForHR", module.TypeSystem.Void, marshal);
throwIfFailed.Parameters.Add(new ParameterDefinition(module.TypeSystem.Int32));
var wrap = new MethodReference("GetObjectForIUnknown", module.TypeSystem.Object, marshal);
wrap.Parameters.Add(new ParameterDefinition(module.TypeSystem.IntPtr));

body.InitLocals = true;
var classId = new VariableDefinition(guid);
var interfaceId = new VariableDefinition(guid);
var result = new VariableDefinition(module.TypeSystem.IntPtr);
body.Variables.Add(classId);
body.Variables.Add(interfaceId);
body.Variables.Add(result);
var il = body.GetILProcessor();
foreach (var instruction in new[]
{
    il.Create(OpCodes.Stloc, interfaceId),
    il.Create(OpCodes.Stloc, classId),
    il.Create(OpCodes.Ldloca, classId),
    il.Create(OpCodes.Ldloca, interfaceId),
    il.Create(OpCodes.Ldloca, result),
    il.Create(OpCodes.Call, export),
    il.Create(OpCodes.Call, throwIfFailed),
    il.Create(OpCodes.Ldloc, result),
    il.Create(OpCodes.Call, wrap),
})
{
    il.InsertBefore(call, instruction);
}
il.Remove(call);

// Mono cannot create a second wrapper for a COM object. On a single thread, one will do.
foreach (var reference in module.GetMemberReferences())
{
    if (reference is MethodReference { Name: "GetUniqueObjectForIUnknown" })
    {
        reference.Name = "GetObjectForIUnknown";
    }
}

// Mono reads a private field here, where the .NET Framework asks the overridden Constructor.
var attribute = new TypeReference("System.Reflection", "CustomAttributeData", module, module.TypeSystem.CoreLibrary);
var constructorInfo = new TypeReference("System.Reflection", "ConstructorInfo", module, module.TypeSystem.CoreLibrary);
var member = new TypeReference("System.Reflection", "MemberInfo", module, module.TypeSystem.CoreLibrary);
var type = new TypeReference("System", "Type", module, module.TypeSystem.CoreLibrary);
var constructor = new MethodReference("get_Constructor", constructorInfo, attribute) { HasThis = true };
var declaringType = new MethodReference("get_DeclaringType", type, member) { HasThis = true };
foreach (var method in module.GetTypes().SelectMany(type => type.Methods).Where(method => method.HasBody))
{
    foreach (var instruction in method.Body.Instructions.ToArray())
    {
        if (instruction.Operand is MethodReference
            { Name: "get_AttributeType", DeclaringType.FullName: "System.Reflection.CustomAttributeData" })
        {
            instruction.OpCode = OpCodes.Callvirt;
            instruction.Operand = constructor;
            method.Body.GetILProcessor().InsertAfter(instruction, Instruction.Create(OpCodes.Callvirt, declaringType));
        }
    }
}

// In .NET, '==' asks the types themselves whether they are equal, unless one belongs to the runtime. In Mono
// it compares references, so 'bool?' would never equal 'bool?' here, and attached properties of it get lost.
var getType = new MethodReference("GetType", type, module.TypeSystem.Object) { HasThis = true };
var equals = new MethodReference("Equals", module.TypeSystem.Boolean, module.TypeSystem.Object) { HasThis = true };
equals.Parameters.Add(new ParameterDefinition(module.TypeSystem.Object));
var handle = new TypeReference("System", "RuntimeTypeHandle", module, module.TypeSystem.CoreLibrary, true);
var fromHandle = new MethodReference("GetTypeFromHandle", type, type);
fromHandle.Parameters.Add(new ParameterDefinition(handle));
var same = new MethodDefinition(
    "SameType", MethodAttributes.Assembly | MethodAttributes.Static | MethodAttributes.HideBySig, module.TypeSystem.Boolean);
same.Parameters.Add(new ParameterDefinition(type));
same.Parameters.Add(new ParameterDefinition(type));
dispenser.Methods.Add(same);
var code = same.Body.GetILProcessor();
var yes = code.Create(OpCodes.Ldc_I4_1);
var no = code.Create(OpCodes.Ldc_I4_0);
code.Emit(OpCodes.Ldarg_0);
code.Emit(OpCodes.Ldarg_1);
code.Emit(OpCodes.Beq, yes);
foreach (var argument in new[] { OpCodes.Ldarg_0, OpCodes.Ldarg_1 })
{
    code.Emit(argument);
    code.Emit(OpCodes.Brfalse, no);
    code.Emit(argument);
    code.Emit(OpCodes.Callvirt, getType);
    code.Emit(OpCodes.Ldtoken, module.TypeSystem.Object);
    code.Emit(OpCodes.Call, fromHandle);
    code.Emit(OpCodes.Callvirt, getType);
    code.Emit(OpCodes.Beq, no);
}
code.Emit(OpCodes.Ldarg_0);
code.Emit(OpCodes.Ldarg_1);
code.Emit(OpCodes.Callvirt, equals);
code.Emit(OpCodes.Ret);
code.Append(yes);
code.Emit(OpCodes.Ret);
code.Append(no);
code.Emit(OpCodes.Ret);
foreach (var method in module.GetTypes().SelectMany(type => type.Methods).Where(method => method.HasBody))
{
    foreach (var instruction in method.Body.Instructions.ToArray())
    {
        if (instruction.Operand is not MethodReference
            { Name: "op_Equality" or "op_Inequality", DeclaringType.FullName: "System.Type" } comparison)
        {
            continue;
        }
        instruction.Operand = same;
        if (comparison.Name == "op_Inequality")
        {
            // Backwards, because each one goes right behind the call.
            var processor = method.Body.GetILProcessor();
            processor.InsertAfter(instruction, Instruction.Create(OpCodes.Ceq));
            processor.InsertAfter(instruction, Instruction.Create(OpCodes.Ldc_I4_0));
        }
    }
}
module.Write(args[1]);
