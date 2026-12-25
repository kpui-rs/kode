// @author kongweiguang

//! Keyword, type, and shader semantic lookup tables for `Language`.

use super::Language;

/// Returns the canonical space-delimited keyword list for `language` (single source of truth).
pub(crate) fn keyword_words(language: Language) -> &'static str {
    match language {
        Language::Rust => "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self static struct super trait true type unsafe use where while",
        Language::C => "auto break case char const continue default do double else enum extern float for goto if inline int long register restrict return short signed sizeof static struct switch typedef union unsigned void volatile while _Bool _Complex",
        Language::Cpp => "alignas auto bool break case catch char class const constexpr continue decltype delete do double else enum explicit export extern false float for friend if inline int long namespace new noexcept nullptr operator private protected public register return short signed sizeof static struct switch template this throw true try typedef typename union using virtual void volatile while",
        Language::CSharp => "abstract as async await base bool break byte case catch char checked class const continue decimal default delegate do double else enum event explicit extern false finally fixed float for foreach goto if implicit in int interface internal is lock long namespace new null object operator out override params private protected public readonly ref return sbyte sealed short sizeof stackalloc static string struct switch this throw true try typeof uint ulong unchecked unsafe ushort using var virtual void volatile while",
        Language::Hlsl => "break case cbuffer compile const continue default discard do else extern for groupshared if in inout linear namespace nointerpolation noperspective out packoffset pass register return sample static struct switch tbuffer technique true false uniform volatile while",
        Language::Glsl => "attribute break buffer case centroid const continue default discard do else false flat for highp if in inout invariant layout lowp mediump noperspective out precision return shared smooth struct subroutine switch true uniform varying while",
        Language::Wgsl => "alias break case const continuing default diagnostic discard else enable false fn for if let loop override requires return struct switch true var while",
        Language::JavaScript | Language::Jsx => "async await break case catch class const continue debugger default delete do else export extends false finally for from function if import in instanceof let new null of return static super switch this throw true try typeof undefined var void while with yield",
        Language::TypeScript | Language::Tsx => "async await break case catch class const continue debugger default delete do else export extends false finally for from function if import in instanceof interface let namespace new null of private protected public readonly return static super switch this throw true try type typeof undefined var void while with yield",
        Language::Python => "and as assert async await break class continue def del elif else except False finally for from global if import in is lambda nonlocal not or pass raise return True try while with yield None",
        Language::Go => "break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var nil true false",
        Language::Java => "abstract assert boolean break byte case catch char class const continue default do double else enum extends false final finally float for goto if implements import instanceof int interface long native new null package permits private protected public record return sealed short static strictfp super switch synchronized this throw throws transient true try var void volatile while",
        Language::Kotlin => "abstract actual annotation as break by catch class companion const constructor continue crossinline data delegate do dynamic else enum expect external false final finally for fun get if import in infix init inline inner interface internal is lateinit noinline null object open operator out override package private protected public reified return sealed set super suspend tailrec this throw true try typealias typeof val var vararg when where while",
        Language::Lua => "and break do else elseif end false for function goto if in local nil not or repeat return then true until while",
        Language::Ruby => "BEGIN END alias and begin break case class def defined do else elsif end ensure false for if in module next nil not or redo rescue retry return self super then true undef unless until when while yield",
        Language::Php => "abstract and array as break callable case catch class clone const continue declare default do echo else elseif empty enddeclare endfor endforeach endif endswitch endwhile enum eval exit extends false final finally fn for foreach function global goto if implements include include_once instanceof insteadof interface isset list match namespace new null or print private protected public readonly require require_once return static switch throw trait true try unset use var while xor yield",
        Language::Swift => "actor as associatedtype async await break case catch class continue default defer deinit do else enum extension fallthrough false fileprivate for func get guard if import in init inout internal is let mutating nil nonmutating open operator override private protocol public repeat rethrows return self Self set static struct subscript super switch throw throws true try typealias var where while",
        Language::Zig => "addrspace align allowzero and anyframe anytype asm async await break callconv catch comptime const continue defer else enum errdefer error export extern false fn for if inline linksection noalias noinline nosuspend null or orelse packed pub resume return struct suspend switch test threadlocal true try undefined union unreachable usingnamespace var volatile while",
        Language::Json => "true false null",
        Language::Toml => "true false",
        Language::Yaml | Language::Ini => "true false null yes no on off",
        Language::Markdown | Language::Css | Language::Html | Language::Xml | Language::GitIgnore => "",
        Language::Shell => "case do done elif else esac fi for function if in select then time until while",
        Language::PowerShell => "begin break catch class continue data do dynamicparam else elseif end enum exit filter finally for foreach from function if in param process return switch throw trap try until using var while",
        Language::Dockerfile => "add arg cmd copy entrypoint env expose from healthcheck label maintainer onbuild run shell stop_signal user volume workdir",
        Language::Makefile => "define endef else endif export ifdef ifeq ifndef ifneq include override private sinclude undefine unexport vpath",
        Language::CMake => "add_compile_definitions add_executable add_library add_subdirectory cmake_minimum_required configure_file find_package include install message project set target_compile_definitions target_include_directories target_link_libraries",
        Language::Sql => "all alter and as asc begin between by case cast check column commit constraint create cross current_date current_time database default delete desc distinct drop else end except exists false fetch for foreign from full grant group having in index inner insert intersect into is join left like limit not null offset on or order outer primary references right rollback select set table then true union unique update using values view when where with",
    }
}

/// Returns whether an identifier is a reserved keyword in the selected language.
pub(in super::super) fn is_keyword(language: Language, word: &str) -> bool {
    keyword_words(language).split_ascii_whitespace().any(|candidate| {
        candidate == word
            || (matches!(language, Language::Sql | Language::Ini)
                && candidate.eq_ignore_ascii_case(word))
    })
}

/// Returns whether an identifier is a built-in type name in the selected language.
pub(in super::super) fn is_type(language: Language, word: &str) -> bool {
    let types = match language {
        Language::Rust => {
            "bool char str String Option Result Vec u8 u16 u32 u64 usize i8 i16 i32 i64 isize f32 f64"
        }
        Language::C | Language::Cpp | Language::CSharp => {
            "bool char double float int long short size_t void wchar_t string object"
        }
        Language::Hlsl => {
            "void bool int uint dword half float double min16float min10float min16int min16uint float2 float3 float4 float2x2 float3x3 float4x4 half2 half3 half4 int2 int3 int4 uint2 uint3 uint4 bool2 bool3 bool4 double2 double3 double4 matrix vector Texture1D Texture2D Texture3D TextureCube Texture2DArray RWTexture2D Buffer StructuredBuffer RWStructuredBuffer ByteAddressBuffer SamplerState SamplerComparisonState"
        }
        Language::Glsl => {
            "void bool int uint float double vec2 vec3 vec4 ivec2 ivec3 ivec4 uvec2 uvec3 uvec4 bvec2 bvec3 bvec4 dvec2 dvec3 dvec4 mat2 mat3 mat4 mat2x3 mat3x2 mat3x4 mat4x3 sampler1D sampler2D sampler3D samplerCube sampler2DArray sampler2DShadow image2D"
        }
        Language::Wgsl => {
            "bool i32 u32 f32 f16 vec2 vec3 vec4 vec2f vec3f vec4f vec2i vec3i vec4i vec2u vec3u vec4u mat2x2 mat3x3 mat4x4 mat2x2f mat3x3f mat4x4f array ptr atomic sampler sampler_comparison texture_1d texture_2d texture_3d texture_cube texture_storage_2d"
        }
        Language::JavaScript | Language::TypeScript | Language::Jsx | Language::Tsx => {
            "Array BigInt Boolean Date Map Number Object Promise Set String Symbol unknown never"
        }
        Language::Python => "bool dict float int list object set str tuple",
        Language::Go => "bool byte complex128 error float32 float64 int int64 rune string uint",
        Language::Java => {
            "boolean byte char double float int long short void Boolean Double Integer List Long Map Object Optional Set String"
        }
        Language::Kotlin => {
            "Any Boolean Byte Char Double Float Int List Long Map MutableList MutableMap MutableSet Nothing Set Short String Unit"
        }
        Language::Lua => "any boolean function nil number string table thread userdata",
        Language::Ruby => "Array Boolean Float Hash Integer Numeric Object Proc Range Regexp String Symbol",
        Language::Php => "bool int float string array object callable iterable mixed void never self parent static",
        Language::Swift => "Any AnyObject Bool Character Double Float Int Int8 Int16 Int32 Int64 UInt UInt8 UInt16 UInt32 UInt64 String Optional Result Array Dictionary Set Void",
        Language::Zig => "bool void noreturn type anyerror comptime_int comptime_float i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize f16 f32 f64 f128 c_int c_char c_void",
        _ => return false,
    };
    types
        .split_ascii_whitespace()
        .any(|candidate| candidate == word)
}

/// Returns whether an identifier is a GPU shader semantic or built-in function name.
pub(in super::super) fn is_shader_semantic_or_builtin(language: Language, word: &str) -> bool {
    if !matches!(language, Language::Hlsl | Language::Glsl | Language::Wgsl) {
        return false;
    }
    let items = match language {
        Language::Hlsl => {
            "POSITION POSITION0 NORMAL NORMAL0 TANGENT TANGENT0 COLOR COLOR0 COLOR1 TEXCOORD TEXCOORD0 TEXCOORD1 TEXCOORD2 SV_Position SV_Target SV_Target0 SV_Target1 SV_Depth SV_VertexID SV_InstanceID SV_IsFrontFace SV_DispatchThreadID SV_GroupID SV_GroupThreadID SV_GroupIndex mul dot cross normalize clamp lerp saturate smoothstep step pow sqrt rsqrt abs min max floor ceil frac sin cos tan atan2 reflect refract length distance ddx ddy fwidth discard clip Sample SampleLevel Load"
        }
        Language::Glsl => {
            "gl_Position gl_FragColor gl_FragCoord gl_VertexID gl_InstanceID gl_GlobalInvocationID gl_LocalInvocationID dot cross normalize clamp mix smoothstep step pow sqrt inversesqrt abs min max floor ceil fract sin cos tan atan reflect refract length distance dFdx dFdy fwidth texture textureLod texelFetch imageLoad imageStore"
        }
        Language::Wgsl => {
            "dot cross normalize clamp mix smoothstep step pow sqrt inverseSqrt abs min max floor ceil fract sin cos tan atan2 reflect refract length distance dpdx dpdy fwidth textureSample textureSampleLevel textureLoad textureStore"
        }
        _ => return false,
    };
    items
        .split_ascii_whitespace()
        .any(|candidate| candidate == word)
}
