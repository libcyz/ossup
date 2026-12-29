cmake_minimum_required(VERSION 3.16)
project(libossup VERSION 0.1.0 LANGUAGES C)

include(CheckCSourceCompiles)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

option(OSSUP_ENABLE_ASAN "Enable AddressSanitizer and UBSan in Debug builds" ON)
option(OSSUP_BUILD_TESTS "Build libossup unit tests" ON)
option(OSSUP_ENABLE_MPV "Enable embedded libmpv playback when available" ON)

find_package(CURL REQUIRED)
find_package(OpenSSL REQUIRED)
find_package(ZLIB REQUIRED)
find_package(Threads REQUIRED)

set(OSSUP_HAVE_MPV OFF)
if(OSSUP_ENABLE_MPV)
	find_path(MPV_INCLUDE_DIR mpv/client.h)
	find_library(MPV_LIBRARY mpv)
	if(MPV_INCLUDE_DIR AND MPV_LIBRARY)
		set(OSSUP_HAVE_MPV ON)
		message(STATUS "libossup: found libmpv (${MPV_LIBRARY})")
	else()
		message(STATUS "libossup: libmpv not found; media player built as stub")
	endif()
else()
	message(STATUS "libossup: libmpv disabled; media player built as stub")
endif()

set(OSSUP_USE_ASAN OFF)
if(OSSUP_ENABLE_ASAN AND NOT MSVC AND CMAKE_BUILD_TYPE STREQUAL "Debug")
	set(CMAKE_REQUIRED_FLAGS "-fsanitize=address,undefined")
	set(CMAKE_REQUIRED_LINK_OPTIONS "-fsanitize=address,undefined")
	check_c_source_compiles("int main(void) { return 0; }" HAVE_ASAN_UBSAN)
	unset(CMAKE_REQUIRED_FLAGS)
	unset(CMAKE_REQUIRED_LINK_OPTIONS)
	if(HAVE_ASAN_UBSAN)
		set(OSSUP_USE_ASAN ON)
	else()
		message(STATUS "libossup: ASan/UBSan runtime not installed; building without sanitizers")
	endif()
endif()

add_library(ossup_vendor STATIC
	vendor/cJSON.c
	vendor/yxml.c
)
target_include_directories(ossup_vendor SYSTEM PUBLIC ${CMAKE_CURRENT_SOURCE_DIR}/vendor)

set(OSSUP_SOURCES
	src/internal/buf.c
	src/util.c
	src/cfg.c
	src/sign.c
	src/http.c
	src/list.c
	src/preview.c
	src/zip_remote.c
	src/direct.c
	src/stream_proxy.c
	src/media.c
	src/transfer.c
)

if(WIN32)
	list(APPEND OSSUP_SOURCES src/internal/pal_win32.c)
else()
	list(APPEND OSSUP_SOURCES src/internal/pal_posix.c)
endif()

add_library(ossup STATIC ${OSSUP_SOURCES})
target_include_directories(ossup
	PUBLIC  ${CMAKE_CURRENT_SOURCE_DIR}/include
	PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src
)
target_link_libraries(ossup
	PRIVATE ossup_vendor
	PUBLIC  CURL::libcurl OpenSSL::Crypto ZLIB::ZLIB Threads::Threads
)
if(OSSUP_HAVE_MPV)
	target_compile_definitions(ossup PRIVATE OSSUP_HAVE_MPV=1)
	target_include_directories(ossup PRIVATE ${MPV_INCLUDE_DIR})
	target_link_libraries(ossup PUBLIC ${MPV_LIBRARY})
endif()
if(APPLE)
	target_link_libraries(ossup PUBLIC iconv)
endif()
if(WIN32)
	target_link_libraries(ossup PUBLIC ws2_32 crypt32)
endif()

function(ossup_apply_flags target_name)
	if(MSVC)
		target_compile_definitions(${target_name} PRIVATE _CRT_SECURE_NO_WARNINGS)
		target_compile_options(${target_name} PRIVATE
			/W4 /WX /experimental:c11atomics /wd4127
		)
	else()
		target_compile_options(${target_name} PRIVATE
			-Wall -Wextra -Werror -Wshadow -Wconversion
		)
		if(OSSUP_USE_ASAN)
			target_compile_options(${target_name} PRIVATE
				-fsanitize=address,undefined -fno-omit-frame-pointer
			)
			target_link_options(${target_name} PRIVATE
				-fsanitize=address,undefined
			)
		endif()
	endif()
endfunction()

ossup_apply_flags(ossup)

if(OSSUP_BUILD_TESTS)
	enable_testing()

	function(ossup_add_test test_name src_file)
		add_executable(test_${test_name} ${src_file})
		target_include_directories(test_${test_name} PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/src)
		target_link_libraries(test_${test_name} PRIVATE ossup)
		ossup_apply_flags(test_${test_name})
		# Keep <assert.h> active in Release builds so assertions execute and stay referenced.
		if(MSVC)
			target_compile_options(test_${test_name} PRIVATE /UNDEBUG)
		else()
			target_compile_options(test_${test_name} PRIVATE -UNDEBUG)
		endif()
		add_test(NAME ${test_name} COMMAND test_${test_name})
	endfunction()

	ossup_add_test(phase1 tests/test_phase1.c)
	ossup_add_test(phase2 tests/test_phase2.c)
	ossup_add_test(phase3 tests/test_phase3.c)
	ossup_add_test(phase4 tests/test_phase4.c)
	ossup_add_test(phase5 tests/test_phase5.c)
endif()
