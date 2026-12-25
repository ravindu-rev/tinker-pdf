# What the projections of the facade are, beside what its sources say
# (docs/design/bindings-write.md, *The projection is generated*). A line is a
# word and what it says; xtask/src/projection/spec.rs reads them.

area basics
step SU-12.77
cross Rect::* Quad::* BuildInfo build_info
# They take the object model's `Object` and `Dict`.
leave Rect::from_array SU-12.29
leave Rect::of SU-12.29
leave Rect::read SU-12.29
script first-values
