#:package Mono.Cecil@0.11.6
#:property ManagePackageVersionsCentrally=false
#:property TreatWarningsAsErrors=false
#:property PublishAot=false

// Usage: patch-xaml-compiler <XamlCompiler.exe> <output>
//
// The XAML compiler reads assemblies through a COM component of the .NET Framework that Wine's
// Mono lacks. The coreclr.dll of .NET exports the same component, so the copy gets it from there.
// Mono cannot create a second wrapper for a COM object either; on a single thread one will do.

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
module.Write(args[1]);
