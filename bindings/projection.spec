# What the projections of the facade are, beside what its sources say
# (docs/design/bindings-write.md, *The projection is generated*). A line is a
# word and what it says; xtask/src/projection/spec.rs reads them.

# The live objects some surface has by hand, by what it calls each there: their
# own names, or the ones after `=`.
carried Document all
carried DocumentEditor all=Editor
carried DocumentBuilder all=Builder dotnet=DocumentBuilder python=DocumentBuilder
carried PageBuilder all
carried EditCheckpoint all=Checkpoint

# Those a name (7.3.5) is a number of.
interns Document DocumentEditor DocumentBuilder Page

area basics
step SU-12.77
cross Rect::* Quad::* BuildInfo build_info
# They take the object model's `Object` and `Dict`.
leave Rect::from_array SU-12.29
leave Rect::of SU-12.29
leave Rect::read SU-12.29
script first-values

area warnings
step SU-12.28
cross WarningKind::* MultipleMasterInstance::* CalculatorToken::*
cross HandlerNote::* CMapSection::* CMapWarning::* ProgramKey::* RichTextFault::* cbz::InflateWarning::*
cross Sanitise::* SanitiseReport::* Removal::* RemovedEntry::* PathStep::* EntryHolder::* DeletedObject::*
cross ObjRef
script warning-kinds

area documents
step SU-12.27
cross Page Document::page Document::pages Document::readable Document::permissions Document::auth_level
cross Page::index Page::rotation Page::user_unit
cross Page::media_box Page::crop_box Page::bleed_box Page::trim_box Page::art_box
cross Permissions::* PageBoundary::* Metadata::* Date::* Trapped::* MetadataSync::*
cross OutlineItem::* Destination Target DestKind AttachError AuthError AuthLevel DocumentError PageLabelError
cross Defect::* DefectKind::* Tier::* kind_counts tier_counts
cross DocumentEditor::page_box DocumentEditor::page_rotation DocumentEditor::set_info DocumentEditor::validate
# What those say with.
cross TreeWriteError::* LadderLevel::* OutlineStyle::*
cross ScriptPolicy ScriptPolicy::bits ScriptPolicy::from_bits EventVerdict::* CalcError::* FillRejection::* FillError::* ScriptError::* Trigger::*
number Permissions raw from_raw
number ScriptPolicy bits from_bits
script documents
