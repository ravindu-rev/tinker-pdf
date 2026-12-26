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

# Those a name (7.3.5) is a number of, and the calls that take what another
# document names beside what their answer does.
interns Document DocumentEditor DocumentBuilder Page CosDocument
table CosDocument::difference theirs=other
table DocumentEditor::difference theirs=other
table DocumentEditor::graft value=map

# What another part of the facade holds as well.
shared CosDocument CountingSource ShreddedSource

# The traits an object of any type of crosses.
trait ByteSource SliceSource CountingSource ShreddedSource
trait FontProvider SimpleFontProvider
generic CountingSource S=ByteSource
generic ShreddedSource S=ByteSource

# Names every language has a type of its own for.
name Object PdfObject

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
cross EventVerdict::* CalcError::* FillRejection::* FillError::* ScriptError::* Trigger::*
number Permissions raw from_raw
number ScriptPolicy bits from_bits
script documents

area model
step SU-12.29
cross Document::shared_cos CosDocument CosDocument::auth_level CosDocument::authenticate CosDocument::bytes
cross CosDocument::catalog CosDocument::difference CosDocument::encrypt_params CosDocument::get
cross CosDocument::header_version CosDocument::is_encrypted CosDocument::last_startxref
cross CosDocument::max_object_number CosDocument::object_stream_decodes CosDocument::open
cross CosDocument::open_appended CosDocument::permissions CosDocument::reopen CosDocument::resolve
cross CosDocument::resolve_key CosDocument::revision_count CosDocument::revision_range
cross CosDocument::revision_bytes CosDocument::revision_changes CosDocument::at_revision
cross CosDocument::roll_back CosDocument::revisions CosDocument::stream_decoded
cross CosDocument::stream_image_input CosDocument::stream_raw CosDocument::stream_raw_encrypted
cross CosDocument::trailer CosDocument::warnings CosDocument::xref
cross Object::* Dict::* PdfString::* StreamObj::* ObjRef::new XrefEntry::* XrefTable::* Revision::*
cross CosError::*
cross Rect::from_array Rect::of Rect::read
wraps Dict entries from_entries
generic Rect::of R=CosDocument
generic Rect::read R=CosDocument
# A place to change a value in, and a size asked for in advance.
leave Dict::values_mut refused
leave Dict::with_capacity refused
# What those say with.
cross CosOpenError Reopened FullOpen EncryptParams CryptFilterParams FilterError Capability Warning
cross RevisionError::* RevisionChanges::* ObjectChange::* ObjectChangeKind::* Difference::* DifferenceKind::*
script object-model

area object_edits
step SU-12.30
cross DocumentEditor::new DocumentEditor::shared_document DocumentEditor::view DocumentEditor::allocate
cross DocumentEditor::get DocumentEditor::put DocumentEditor::put_stream StreamData DocumentEditor::delete
cross DocumentEditor::object_at DocumentEditor::entry_at DocumentEditor::set_entry DocumentEditor::remove_entry
cross ObjectPath::* ObjectPathError::* Document::graft_map GraftMap::* DocumentEditor::graft
cross DocumentEditor::graft_page DocumentEditor::copy_object DocumentEditor::difference
cross DocumentEditor::catalog DocumentEditor::set_catalog DocumentEditor::set_trailer_entry
cross DocumentEditor::add_name_tree DocumentEditor::add_number_tree DocumentEditor::page_ref
cross DocumentEditor::page_refs DocumentEditor::stream_bytes DocumentEditor::changed_numbers
cross DocumentEditor::has_changed
leave GraftMap::source refused
script object-edits

area sources
step SU-12.31
cross ByteSource SliceSource::* CountingSource::* ShreddedSource::* SourceMiss::* CHUNK_SIZE
cross Document::open_streaming OpenError::* ArchiveRefusal::*
cross Document::is_streamed Document::whole_file_fetched Document::main_table_fetched
cross Document::first_page_end Document::ladder_level
cross CosDocument::open_source CosDocument::is_streamed CosDocument::first_page_end
cross CosDocument::first_page_object CosDocument::main_table_fetched CosDocument::hint_tables_read
cross CosDocument::whole_file_fetched CosDocument::ladder_level CosDocument::complete_validation
cross CosDocument::answers_as_buffered
script sources

area font_seam
step SU-12.32
cross FontProvider SimpleFontProvider::* fonts::bundled FontRequest::* CharacterCollection::*
cross FaceDescription::* describe_faces face_of_member MAX_DESCRIBED_FACES
cross Document::with_fonts Document::with_metric_matching Document::metric_matching
script font-seam

area scripts
step SU-12.33
cross Script::* ScriptBudget::* ScriptScope::* ScriptSummary::* DocumentScript::* ScriptPolicy::*
cross Document::catalog_scripts Document::document_scripts Document::script_summary
script document-scripts
