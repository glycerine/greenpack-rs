// Package gocompat holds Go types whose greenpack encoding the Rust port
// must match but that the deleg3 schema does not use. Its tests pin what
// greenpack v0.544.0 writes and accepts (crusty/greenpack-rs/PLAN.md).
package gocompat

import "time"

//go:generate greenpack

// Times covers the two built-in extensions: time.Time (ext 5) and
// time.Duration (ext 7).
type Times struct {
	At  time.Time     `zid:"0"`
	Dur time.Duration `zid:"1"`
}
