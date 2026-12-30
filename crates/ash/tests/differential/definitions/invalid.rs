// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Domain("Bad.Domain", BadDomain::try_domain),
        Definition::Resource("Bad.Author", BadAuthor::try_resource),
        Definition::Resource("Bad.Post", BadPost::try_resource),
        Definition::Resource("Bad.Tag", BadTag::try_resource),
        Definition::Resource("Bad.PostTag", BadPostTag::try_resource),
        Definition::Resource("Bad.Stay", BadStay::try_resource),
        Definition::Resource("Bad.Embedded", BadEmbedded::try_resource),
        Definition::Resource("Bad.Reserved0", BadReserved0::try_resource),
        Definition::Resource("Bad.Reserved1", BadReserved1::try_resource),
        Definition::Resource("Bad.Reserved2", BadReserved2::try_resource),
        Definition::Resource("Bad.Reserved3", BadReserved3::try_resource),
        Definition::Resource("Bad.Reserved4", BadReserved4::try_resource),
        Definition::Resource("Bad.Reserved5", BadReserved5::try_resource),
        Definition::Resource("Bad.Reserved6", BadReserved6::try_resource),
        Definition::Resource("Bad.Reserved7", BadReserved7::try_resource),
        Definition::Resource("Bad.Reserved8", BadReserved8::try_resource),
        Definition::Resource("Bad.ReservedStar", BadReservedStar::try_resource),
        Definition::Resource("Bad.ReservedRelationship", BadReservedRelationship::try_resource),
        Definition::Resource("Bad.ReservedHasMany", BadReservedHasMany::try_resource),
        Definition::Resource("Bad.ReservedCalculation", BadReservedCalculation::try_resource),
        Definition::Resource("Bad.ReservedAggregate", BadReservedAggregate::try_resource),
        Definition::Resource("Bad.ReservedTwo", BadReservedTwo::try_resource),
        Definition::Resource("Bad.TwoAttributes", BadTwoAttributes::try_resource),
        Definition::Resource("Bad.AttributeAndCalculation", BadAttributeAndCalculation::try_resource),
        Definition::Resource("Bad.AttributeAndRelationship", BadAttributeAndRelationship::try_resource),
        Definition::Resource("Bad.ThreeFields", BadThreeFields::try_resource),
        Definition::Resource("Bad.CalculationAndAggregate", BadCalculationAndAggregate::try_resource),
        Definition::Resource("Bad.TwoTimestamps", BadTwoTimestamps::try_resource),
        Definition::Resource("Bad.NilPrimaryKey", BadNilPrimaryKey::try_resource),
        Definition::Resource("Bad.NilCompositeKey", BadNilCompositeKey::try_resource),
        Definition::Resource("Bad.NoPrimaryKey", BadNoPrimaryKey::try_resource),
        Definition::Resource("Bad.NoFieldsWithRead", BadNoFieldsWithRead::try_resource),
        Definition::Resource("Bad.OnlyGeneric", BadOnlyGeneric::try_resource),
        Definition::Resource("Bad.KeyNotRequired", BadKeyNotRequired::try_resource),
        Definition::Resource("Bad.NoKeyWithoutActions", BadNoKeyWithoutActions::try_resource),
        Definition::Resource("Bad.BelongsToPrimaryKey", BadBelongsToPrimaryKey::try_resource),
        Definition::Resource("Bad.BelongsToPrimaryKeyFine", BadBelongsToPrimaryKeyFine::try_resource),
        Definition::Resource("Bad.CompositeSimple", BadCompositeSimple::try_resource),
        Definition::Resource("Bad.Default0", BadDefault0::try_resource),
        Definition::Resource("Bad.Default1", BadDefault1::try_resource),
        Definition::Resource("Bad.Default2", BadDefault2::try_resource),
        Definition::Resource("Bad.Default3", BadDefault3::try_resource),
        Definition::Resource("Bad.Default4", BadDefault4::try_resource),
        Definition::Resource("Bad.Default5", BadDefault5::try_resource),
        Definition::Resource("Bad.Default6", BadDefault6::try_resource),
        Definition::Resource("Bad.Default7", BadDefault7::try_resource),
        Definition::Resource("Bad.Default8", BadDefault8::try_resource),
        Definition::Resource("Bad.Default9", BadDefault9::try_resource),
        Definition::Resource("Bad.Default10", BadDefault10::try_resource),
        Definition::Resource("Bad.Default11", BadDefault11::try_resource),
        Definition::Resource("Bad.Default12", BadDefault12::try_resource),
        Definition::Resource("Bad.Default13", BadDefault13::try_resource),
        Definition::Resource("Bad.Default14", BadDefault14::try_resource),
        Definition::Resource("Bad.Default15", BadDefault15::try_resource),
        Definition::Resource("Bad.Default16", BadDefault16::try_resource),
        Definition::Resource("Bad.UpdateDefault", BadUpdateDefault::try_resource),
        Definition::Resource("Bad.ArgumentDefault", BadArgumentDefault::try_resource),
        Definition::Resource("Bad.CalculationArgumentDefault", BadCalculationArgumentDefault::try_resource),
        Definition::Resource("Bad.MetadataDefault", BadMetadataDefault::try_resource),
        Definition::Resource("Bad.Constraint0", BadConstraint0::try_resource),
        Definition::Resource("Bad.Constraint1", BadConstraint1::try_resource),
        Definition::Resource("Bad.Constraint2", BadConstraint2::try_resource),
        Definition::Resource("Bad.Constraint3", BadConstraint3::try_resource),
        Definition::Resource("Bad.Constraint4", BadConstraint4::try_resource),
        Definition::Resource("Bad.Constraint5", BadConstraint5::try_resource),
        Definition::Resource("Bad.Constraint6", BadConstraint6::try_resource),
        Definition::Resource("Bad.Constraint7", BadConstraint7::try_resource),
        Definition::Resource("Bad.Constraint8", BadConstraint8::try_resource),
        Definition::Resource("Bad.Constraint9", BadConstraint9::try_resource),
        Definition::Resource("Bad.Constraint10", BadConstraint10::try_resource),
        Definition::Resource("Bad.Constraint11", BadConstraint11::try_resource),
        Definition::Resource("Bad.Constraint12", BadConstraint12::try_resource),
        Definition::Resource("Bad.Constraint13", BadConstraint13::try_resource),
        Definition::Resource("Bad.Constraint14", BadConstraint14::try_resource),
        Definition::Resource("Bad.Constraint15", BadConstraint15::try_resource),
        Definition::Resource("Bad.Constraint16", BadConstraint16::try_resource),
        Definition::Resource("Bad.Constraint17", BadConstraint17::try_resource),
        Definition::Resource("Bad.Constraint18", BadConstraint18::try_resource),
        Definition::Resource("Bad.Constraint19", BadConstraint19::try_resource),
        Definition::Resource("Bad.Constraint20", BadConstraint20::try_resource),
        Definition::Resource("Bad.Constraint21", BadConstraint21::try_resource),
        Definition::Resource("Bad.Constraint22", BadConstraint22::try_resource),
        Definition::Resource("Bad.Constraint23", BadConstraint23::try_resource),
        Definition::Resource("Bad.Constraint24", BadConstraint24::try_resource),
        Definition::Resource("Bad.Constraint25", BadConstraint25::try_resource),
        Definition::Resource("Bad.Constraint26", BadConstraint26::try_resource),
        Definition::Resource("Bad.Constraint27", BadConstraint27::try_resource),
        Definition::Resource("Bad.Constraint28", BadConstraint28::try_resource),
        Definition::Resource("Bad.Constraint29", BadConstraint29::try_resource),
        Definition::Resource("Bad.Constraint30", BadConstraint30::try_resource),
        Definition::Resource("Bad.Constraint31", BadConstraint31::try_resource),
        Definition::Resource("Bad.ArgumentConstraint", BadArgumentConstraint::try_resource),
        Definition::Resource("Bad.ReturnsConstraint", BadReturnsConstraint::try_resource),
        Definition::Resource("Bad.CalculationConstraint", BadCalculationConstraint::try_resource),
        Definition::Resource("Bad.MetadataConstraint", BadMetadataConstraint::try_resource),
        Definition::Resource("Bad.ReadArgumentConstraint", BadReadArgumentConstraint::try_resource),
        Definition::Resource("Bad.IdentityKey", BadIdentityKey::try_resource),
        Definition::Resource("Bad.IdentityKeys", BadIdentityKeys::try_resource),
        Definition::Resource("Bad.IdentityOnRelationship", BadIdentityOnRelationship::try_resource),
        Definition::Resource("Bad.IdentityEager", BadIdentityEager::try_resource),
        Definition::Resource("Bad.IdentityPre", BadIdentityPre::try_resource),
        Definition::Resource("Bad.IdentityEagerCalculation", BadIdentityEagerCalculation::try_resource),
        Definition::Resource("Bad.IdentityEagerCalculations", BadIdentityEagerCalculations::try_resource),
        Definition::Resource("Bad.IdentityEagerNoDomain", BadIdentityEagerNoDomain::try_resource),
        Definition::Resource("Bad.IdentityPreNoDomain", BadIdentityPreNoDomain::try_resource),
        Definition::Resource("Bad.TwoIdentities", BadTwoIdentities::try_resource),
        Definition::Resource("Bad.EncryptedIdentity", BadEncryptedIdentity::try_resource),
        Definition::Resource("Bad.AcceptUnknown", BadAcceptUnknown::try_resource),
        Definition::Resource("Bad.AcceptUnknownUpdate", BadAcceptUnknownUpdate::try_resource),
        Definition::Resource("Bad.AcceptUnknownSoft", BadAcceptUnknownSoft::try_resource),
        Definition::Resource("Bad.DefaultAcceptUnknown", BadDefaultAcceptUnknown::try_resource),
        Definition::Resource("Bad.AcceptNotWritable", BadAcceptNotWritable::try_resource),
        Definition::Resource("Bad.AcceptId", BadAcceptId::try_resource),
        Definition::Resource("Bad.RequireNotAccepted", BadRequireNotAccepted::try_resource),
        Definition::Resource("Bad.AllowNilNotAccepted", BadAllowNilNotAccepted::try_resource),
        Definition::Resource("Bad.DefaultsDestroyAccept", BadDefaultsDestroyAccept::try_resource),
        Definition::Resource("Bad.TwoPrimaryReads", BadTwoPrimaryReads::try_resource),
        Definition::Resource("Bad.TwoPrimaryCreate", BadTwoPrimaryCreate::try_resource),
        Definition::Resource("Bad.TwoPrimaryUpdate", BadTwoPrimaryUpdate::try_resource),
        Definition::Resource("Bad.TwoPrimaryDestroy", BadTwoPrimaryDestroy::try_resource),
        Definition::Resource("Bad.TwoPrimaryGeneric", BadTwoPrimaryGeneric::try_resource),
        Definition::Resource("Bad.SameActionName", BadSameActionName::try_resource),
        Definition::Resource("Bad.SameActionNameDefault", BadSameActionNameDefault::try_resource),
        Definition::Resource("Bad.ThreeActions", BadThreeActions::try_resource),
        Definition::Resource("Bad.SamePrimaryName", BadSamePrimaryName::try_resource),
        Definition::Resource("Bad.SameArgument", BadSameArgument::try_resource),
        Definition::Resource("Bad.GetByUnknown", BadGetByUnknown::try_resource),
        Definition::Resource("Bad.GetByNotFilterable", BadGetByNotFilterable::try_resource),
        Definition::Resource("Bad.GetByCalculationNotFilterable", BadGetByCalculationNotFilterable::try_resource),
        Definition::Resource("Bad.GetByAggregateNotFilterable", BadGetByAggregateNotFilterable::try_resource),
        Definition::Resource("Bad.PaginationWithoutKind", BadPaginationWithoutKind::try_resource),
        Definition::Resource("Bad.PaginationNeither", BadPaginationNeither::try_resource),
        Definition::Resource("Bad.FilterArgument", BadFilterArgument::try_resource),
        Definition::Resource("Bad.FilterArguments", BadFilterArguments::try_resource),
        Definition::Resource("Bad.PrimaryReadArguments", BadPrimaryReadArguments::try_resource),
        Definition::Resource("Bad.PrimaryReadFilter", BadPrimaryReadFilter::try_resource),
        Definition::Resource("Bad.PrimaryReadPrepare", BadPrimaryReadPrepare::try_resource),
        Definition::Resource("Bad.PrimaryReadAll", BadPrimaryReadAll::try_resource),
        Definition::Resource("Bad.PrimaryReadSilent", BadPrimaryReadSilent::try_resource),
        Definition::Resource("Bad.NotAtomicChange", BadNotAtomicChange::try_resource),
        Definition::Resource("Bad.NotAtomicChanges", BadNotAtomicChanges::try_resource),
        Definition::Resource("Bad.NotAtomicWhere", BadNotAtomicWhere::try_resource),
        Definition::Resource("Bad.NotAtomicDestroy", BadNotAtomicDestroy::try_resource),
        Definition::Resource("Bad.NotAtomicManual", BadNotAtomicManual::try_resource),
        Definition::Resource("Bad.NotAtomicGlobal", BadNotAtomicGlobal::try_resource),
        Definition::Resource("Bad.NotAtomicAttribute", BadNotAtomicAttribute::try_resource),
        Definition::Resource("Bad.NotAtomicAllowed", BadNotAtomicAllowed::try_resource),
        Definition::Resource("Bad.NotAtomicManage", BadNotAtomicManage::try_resource),
        Definition::Resource("Bad.BelongsToDestination", BadBelongsToDestination::try_resource),
        Definition::Resource("Bad.BelongsToSource", BadBelongsToSource::try_resource),
        Definition::Resource("Bad.HasManyDestination", BadHasManyDestination::try_resource),
        Definition::Resource("Bad.HasManySource", BadHasManySource::try_resource),
        Definition::Resource("Bad.HasOneDestination", BadHasOneDestination::try_resource),
        Definition::Resource("Bad.HasManyUnchecked", BadHasManyUnchecked::try_resource),
        Definition::Resource("Bad.ManyToManyNoThrough", BadManyToManyNoThrough::try_resource),
        Definition::Resource("Bad.ManyToManyWrongJoin", BadManyToManyWrongJoin::try_resource),
        Definition::Resource("Bad.ManyToManySourceOnJoin", BadManyToManySourceOnJoin::try_resource),
        Definition::Resource("Bad.ManyToManyDestinationOnJoin", BadManyToManyDestinationOnJoin::try_resource),
        Definition::Resource("Bad.ManyToManySource", BadManyToManySource::try_resource),
        Definition::Resource("Bad.ManyToManyDestination", BadManyToManyDestination::try_resource),
        Definition::Resource("Bad.IncompatibleTypes", BadIncompatibleTypes::try_resource),
        Definition::Resource("Bad.IncompatibleTypes2", BadIncompatibleTypes2::try_resource),
        Definition::Resource("Bad.CompatibleTypes", BadCompatibleTypes::try_resource),
        Definition::Resource("Bad.ThroughUnknown", BadThroughUnknown::try_resource),
        Definition::Resource("Bad.ThroughUnknownFirst", BadThroughUnknownFirst::try_resource),
        Definition::Resource("Bad.ThroughDestination", BadThroughDestination::try_resource),
        Definition::Resource("Bad.ThroughSimple", BadThroughSimple::try_resource),
        Definition::Resource("Bad.EncryptedKey", BadEncryptedKey::try_resource),
        Definition::Resource("Bad.AggregateField", BadAggregateField::try_resource),
        Definition::Resource("Bad.AggregatePath", BadAggregatePath::try_resource),
        Definition::Resource("Bad.AggregateDeepPath", BadAggregateDeepPath::try_resource),
        Definition::Resource("Bad.AggregateUnrelatedField", BadAggregateUnrelatedField::try_resource),
        Definition::Resource("Bad.AggregateSimple", BadAggregateSimple::try_resource),
        Definition::Resource("Bad.AggregateUnrelatedSimple", BadAggregateUnrelatedSimple::try_resource),
        Definition::Resource("Bad.CalculationArgumentAs", BadCalculationArgumentAs::try_resource),
        Definition::Resource("Bad.CalculationLoad", BadCalculationLoad::try_resource),
        Definition::Resource("Bad.CalculationLoadModule", BadCalculationLoadModule::try_resource),
        Definition::Resource("Bad.CalculationAuto", BadCalculationAuto::try_resource),
        Definition::Resource("Bad.CalculationAutoCycle", BadCalculationAutoCycle::try_resource),
        Definition::Resource("Bad.CalculationAutoSelf", BadCalculationAutoSelf::try_resource),
        Definition::Resource("Bad.CalculationAutoUnknown", BadCalculationAutoUnknown::try_resource),
        Definition::Resource("Bad.TenantNoAttribute", BadTenantNoAttribute::try_resource),
        Definition::Resource("Bad.TenantUnknown", BadTenantUnknown::try_resource),
        Definition::Resource("Bad.TenantContextSimple", BadTenantContextSimple::try_resource),
        Definition::Resource("Bad.TenantContext", BadTenantContext::try_resource),
        Definition::Resource("Bad.TemporalSimple", BadTemporalSimple::try_resource),
        Definition::Resource("Bad.TemporalType", BadTemporalType::try_resource),
        Definition::Resource("Bad.TemporalInner", BadTemporalInner::try_resource),
        Definition::Resource("Bad.TemporalBounds", BadTemporalBounds::try_resource),
        Definition::Resource("Bad.TemporalBounds2", BadTemporalBounds2::try_resource),
        Definition::Resource("Bad.TemporalBounds3", BadTemporalBounds3::try_resource),
        Definition::Resource("Bad.TemporalNil", BadTemporalNil::try_resource),
        Definition::Resource("Bad.TemporalLimit", BadTemporalLimit::try_resource),
        Definition::Resource("Bad.TemporalResolution", BadTemporalResolution::try_resource),
        Definition::Resource("Bad.TemporalFine", BadTemporalFine::try_resource),
        Definition::Resource("Bad.TemporalAccepted", BadTemporalAccepted::try_resource),
        Definition::Resource("Bad.TemporalKeysMissing", BadTemporalKeysMissing::try_resource),
        Definition::Resource("Bad.TemporalKeysWrong", BadTemporalKeysWrong::try_resource),
        Definition::Resource("Bad.TemporalKeysFine", BadTemporalKeysFine::try_resource),
        Definition::Resource("Bad.TemporalKeysSource", BadTemporalKeysSource::try_resource),
        Definition::Resource("Bad.TemporalKeysNeedless", BadTemporalKeysNeedless::try_resource),
        Definition::Resource("Bad.TargetAttribute", BadTargetAttribute::try_resource),
        Definition::Resource("Bad.ManageNoArgument", BadManageNoArgument::try_resource),
        Definition::Resource("Bad.ManageNoArgument2", BadManageNoArgument2::try_resource),
        Definition::Resource("Bad.ManageNoRelationship", BadManageNoRelationship::try_resource),
        Definition::Resource("Bad.ManageThrough", BadManageThrough::try_resource),
        Definition::Resource("Bad.ManageAction", BadManageAction::try_resource),
        Definition::Resource("Bad.ManageAction2", BadManageAction2::try_resource),
        Definition::Resource("Bad.ManageAction3", BadManageAction3::try_resource),
        Definition::Resource("Bad.ManageAction4", BadManageAction4::try_resource),
        Definition::Resource("Bad.ManageIdentity", BadManageIdentity::try_resource),
        Definition::Resource("Bad.InterfaceNotAccepted", BadInterfaceNotAccepted::try_resource),
        Definition::Resource("Bad.InterfaceNotInput", BadInterfaceNotInput::try_resource),
        Definition::Resource("Bad.InterfaceBoth", BadInterfaceBoth::try_resource),
        Definition::Resource("Bad.InterfaceReadArgs", BadInterfaceReadArgs::try_resource),
        Definition::Resource("Bad.InterfaceReadAttribute", BadInterfaceReadAttribute::try_resource),
        Definition::Resource("Bad.InterfaceGeneric", BadInterfaceGeneric::try_resource),
        Definition::Resource("Bad.InterfaceGenericNope", BadInterfaceGenericNope::try_resource),
        Definition::Resource("Bad.InterfaceOptionalRequired", BadInterfaceOptionalRequired::try_resource),
        Definition::Resource("Bad.InterfaceOptionalNope", BadInterfaceOptionalNope::try_resource),
        Definition::Resource("Bad.InterfaceCustomInput", BadInterfaceCustomInput::try_resource),
        Definition::Resource("Bad.InterfaceTwo", BadInterfaceTwo::try_resource),
        Definition::Resource("Bad.InterfaceCalculation", BadInterfaceCalculation::try_resource),
        Definition::Resource("Bad.InterfaceCalculation2", BadInterfaceCalculation2::try_resource),
        Definition::Resource("Bad.InterfaceCalculationNope", BadInterfaceCalculationNope::try_resource),
        Definition::Resource("Bad.Validation0", BadValidation0::try_resource),
        Definition::Resource("Bad.GlobalValidation0", BadGlobalValidation0::try_resource),
        Definition::Resource("Bad.Validation1", BadValidation1::try_resource),
        Definition::Resource("Bad.GlobalValidation1", BadGlobalValidation1::try_resource),
        Definition::Resource("Bad.Where1", BadWhere1::try_resource),
        Definition::Resource("Bad.Validation2", BadValidation2::try_resource),
        Definition::Resource("Bad.Validation3", BadValidation3::try_resource),
        Definition::Resource("Bad.GlobalValidation3", BadGlobalValidation3::try_resource),
        Definition::Resource("Bad.Validation4", BadValidation4::try_resource),
        Definition::Resource("Bad.Validation5", BadValidation5::try_resource),
        Definition::Resource("Bad.Validation6", BadValidation6::try_resource),
        Definition::Resource("Bad.GlobalValidation6", BadGlobalValidation6::try_resource),
        Definition::Resource("Bad.Validation7", BadValidation7::try_resource),
        Definition::Resource("Bad.Validation8", BadValidation8::try_resource),
        Definition::Resource("Bad.Validation9", BadValidation9::try_resource),
        Definition::Resource("Bad.GlobalValidation9", BadGlobalValidation9::try_resource),
        Definition::Resource("Bad.Validation10", BadValidation10::try_resource),
        Definition::Resource("Bad.GlobalValidation10", BadGlobalValidation10::try_resource),
        Definition::Resource("Bad.Where10", BadWhere10::try_resource),
        Definition::Resource("Bad.Validation11", BadValidation11::try_resource),
        Definition::Resource("Bad.GlobalValidation11", BadGlobalValidation11::try_resource),
        Definition::Resource("Bad.Validation12", BadValidation12::try_resource),
        Definition::Resource("Bad.Validation13", BadValidation13::try_resource),
        Definition::Resource("Bad.Validation14", BadValidation14::try_resource),
        Definition::Resource("Bad.Validation15", BadValidation15::try_resource),
        Definition::Resource("Bad.GlobalValidation15", BadGlobalValidation15::try_resource),
        Definition::Resource("Bad.Validation16", BadValidation16::try_resource),
        Definition::Resource("Bad.Validation17", BadValidation17::try_resource),
        Definition::Resource("Bad.Where17", BadWhere17::try_resource),
        Definition::Resource("Bad.GlobalValidationOn", BadGlobalValidationOn::try_resource),
        Definition::Resource("Bad.GlobalValidationTwo", BadGlobalValidationTwo::try_resource),
        Definition::Resource("Bad.PipelineUnknown", BadPipelineUnknown::try_resource),
        Definition::Resource("Bad.PipelineUnknownRead", BadPipelineUnknownRead::try_resource),
        Definition::Resource("Bad.PipelineValidation", BadPipelineValidation::try_resource),
        Definition::Resource("Bad.PipelineSupports", BadPipelineSupports::try_resource),
        Definition::Resource("Bad.PipelineSupports2", BadPipelineSupports2::try_resource),
        Definition::Resource("Bad.TwoPipelines", BadTwoPipelines::try_resource),
        Definition::Resource("Bad.Change0", BadChange0::try_resource),
        Definition::Resource("Bad.Change1", BadChange1::try_resource),
        Definition::Resource("Bad.Change2", BadChange2::try_resource),
        Definition::Resource("Bad.Change3", BadChange3::try_resource),
        Definition::Resource("Bad.Change4", BadChange4::try_resource),
        Definition::Resource("Bad.Change5", BadChange5::try_resource),
        Definition::Resource("Bad.Change6", BadChange6::try_resource),
        Definition::Resource("Bad.Change7", BadChange7::try_resource),
        Definition::Resource("Bad.Change8", BadChange8::try_resource),
        Definition::Resource("Bad.Change9", BadChange9::try_resource),
        Definition::Resource("Bad.Change10", BadChange10::try_resource),
        Definition::Resource("Bad.Change11", BadChange11::try_resource),
        Definition::Resource("Bad.Change12", BadChange12::try_resource),
        Definition::Resource("Bad.Change13", BadChange13::try_resource),
        Definition::Resource("Bad.Change14", BadChange14::try_resource),
        Definition::Resource("Bad.Change15", BadChange15::try_resource),
        Definition::Resource("Bad.Change16", BadChange16::try_resource),
        Definition::Resource("Bad.Change17", BadChange17::try_resource),
        Definition::Resource("Bad.Change18", BadChange18::try_resource),
        Definition::Resource("Bad.Change19", BadChange19::try_resource),
        Definition::Resource("Bad.Change20", BadChange20::try_resource),
        Definition::Resource("Bad.Change21", BadChange21::try_resource),
        Definition::Resource("Bad.ValidationOption0", BadValidationOption0::try_resource),
        Definition::Resource("Bad.ValidationOption1", BadValidationOption1::try_resource),
        Definition::Resource("Bad.ValidationOption2", BadValidationOption2::try_resource),
        Definition::Resource("Bad.ValidationOption3", BadValidationOption3::try_resource),
        Definition::Resource("Bad.ValidationOption4", BadValidationOption4::try_resource),
        Definition::Resource("Bad.ValidationOption5", BadValidationOption5::try_resource),
        Definition::Resource("Bad.ValidationOption6", BadValidationOption6::try_resource),
        Definition::Resource("Bad.ValidationOption7", BadValidationOption7::try_resource),
        Definition::Resource("Bad.ValidationOption8", BadValidationOption8::try_resource),
        Definition::Resource("Bad.ValidationOption9", BadValidationOption9::try_resource),
        Definition::Resource("Bad.ValidationOption10", BadValidationOption10::try_resource),
        Definition::Resource("Bad.ValidationOption11", BadValidationOption11::try_resource),
        Definition::Resource("Bad.ValidationOption12", BadValidationOption12::try_resource),
        Definition::Resource("Bad.ValidationOption13", BadValidationOption13::try_resource),
        Definition::Resource("Bad.ValidationOption14", BadValidationOption14::try_resource),
        Definition::Resource("Bad.ValidationOption15", BadValidationOption15::try_resource),
        Definition::Resource("Bad.ValidationOption16", BadValidationOption16::try_resource),
        Definition::Resource("Bad.ValidationOption17", BadValidationOption17::try_resource),
        Definition::Resource("Bad.ValidationOption18", BadValidationOption18::try_resource),
        Definition::Resource("Bad.ValidationOption19", BadValidationOption19::try_resource),
        Definition::Resource("Bad.ValidationOption20", BadValidationOption20::try_resource),
        Definition::Resource("Bad.ValidationOption21", BadValidationOption21::try_resource),
        Definition::Resource("Bad.ValidationOption22", BadValidationOption22::try_resource),
        Definition::Resource("Bad.PoliciesOnlyExtension", BadPoliciesOnlyExtension::try_resource),
        Definition::Resource("Bad.PolicyEmpty", BadPolicyEmpty::try_resource),
        Definition::Resource("Bad.PolicyGroupEmpty", BadPolicyGroupEmpty::try_resource),
        Definition::Resource("Bad.PolicyGroupBypass", BadPolicyGroupBypass::try_resource),
        Definition::Resource("Bad.BypassForbids", BadBypassForbids::try_resource),
        Definition::Resource("Bad.BypassForbidsUnless", BadBypassForbidsUnless::try_resource),
        Definition::Resource("Bad.FieldPolicyMissing", BadFieldPolicyMissing::try_resource),
        Definition::Resource("Bad.FieldPolicyUnknown", BadFieldPolicyUnknown::try_resource),
        Definition::Resource("Bad.FieldPolicyKey", BadFieldPolicyKey::try_resource),
        Definition::Resource("Bad.FieldPolicyPrivate", BadFieldPolicyPrivate::try_resource),
        Definition::Resource("Bad.FieldPolicyInclude", BadFieldPolicyInclude::try_resource),
        Definition::Resource("Bad.FieldPolicyEmpty", BadFieldPolicyEmpty::try_resource),
        Definition::Resource("Bad.FieldPolicyNoRead", BadFieldPolicyNoRead::try_resource),
        Definition::Resource("Bad.Check0", BadCheck0::try_resource),
        Definition::Resource("Bad.Check1", BadCheck1::try_resource),
        Definition::Resource("Bad.Check2", BadCheck2::try_resource),
        Definition::Resource("Bad.Check3", BadCheck3::try_resource),
        Definition::Resource("Bad.Check4", BadCheck4::try_resource),
        Definition::Resource("Bad.Check5", BadCheck5::try_resource),
        Definition::Resource("Bad.Check6", BadCheck6::try_resource),
        Definition::Resource("Bad.Check7", BadCheck7::try_resource),
        Definition::Resource("Bad.Check8", BadCheck8::try_resource),
        Definition::Resource("Bad.Check9", BadCheck9::try_resource),
        Definition::Resource("Bad.Check10", BadCheck10::try_resource),
        Definition::Resource("Bad.Check11", BadCheck11::try_resource),
        Definition::Resource("Bad.Check12", BadCheck12::try_resource),
        Definition::Resource("Bad.Check13", BadCheck13::try_resource),
        Definition::Resource("Bad.PubSubNoAction", BadPubSubNoAction::try_resource),
        Definition::Resource("Bad.PubSubGeneric", BadPubSubGeneric::try_resource),
        Definition::Resource("Bad.PubSubRead", BadPubSubRead::try_resource),
        Definition::Resource("Bad.PubSubTransform", BadPubSubTransform::try_resource),
        Definition::Resource("Bad.PubSubTransformAll", BadPubSubTransformAll::try_resource),
        Definition::Resource("Bad.PubSubOnlyExtension", BadPubSubOnlyExtension::try_resource),
        Definition::Resource("Bad.PubSubTopicField", BadPubSubTopicField::try_resource),
        Definition::Resource("Bad.EmitUnknown", BadEmitUnknown::try_resource),
        Definition::Resource("Bad.EmitPhase", BadEmitPhase::try_resource),
        Definition::Resource("Bad.EmitDynamic", BadEmitDynamic::try_resource),
        Definition::Resource("Bad.EmitDynamicValues", BadEmitDynamicValues::try_resource),
        Definition::Resource("Bad.EmitDynamicWhere", BadEmitDynamicWhere::try_resource),
        Definition::Resource("Bad.EmitField", BadEmitField::try_resource),
        Definition::Resource("Bad.EmitValue", BadEmitValue::try_resource),
        Definition::Resource("Bad.EmitAttribute", BadEmitAttribute::try_resource),
        Definition::Resource("Bad.EmitRequired", BadEmitRequired::try_resource),
        Definition::Resource("Bad.EmitRequiredGeneric", BadEmitRequiredGeneric::try_resource),
        Definition::Resource("Bad.EmitFine", BadEmitFine::try_resource),
        Definition::Resource("Bad.Listener0", BadListener0::try_resource),
        Definition::Resource("Bad.Listener1", BadListener1::try_resource),
        Definition::Resource("Bad.Listener2", BadListener2::try_resource),
        Definition::Resource("Bad.Listener3", BadListener3::try_resource),
        Definition::Resource("Bad.Listener4", BadListener4::try_resource),
        Definition::Resource("Bad.Listener5", BadListener5::try_resource),
        Definition::Resource("Bad.Listener6", BadListener6::try_resource),
        Definition::Resource("Bad.Listener7", BadListener7::try_resource),
        Definition::Resource("Bad.Listener8", BadListener8::try_resource),
        Definition::Resource("Bad.Listener9", BadListener9::try_resource),
        Definition::Resource("Bad.Listener10", BadListener10::try_resource),
        Definition::Resource("Bad.Listener11", BadListener11::try_resource),
        Definition::Resource("Bad.Listener12", BadListener12::try_resource),
        Definition::Resource("Bad.Listener13", BadListener13::try_resource),
        Definition::Resource("Bad.Listener14", BadListener14::try_resource),
        Definition::Resource("Bad.Listener15", BadListener15::try_resource),
        Definition::Resource("Bad.Listener16", BadListener16::try_resource),
        Definition::Resource("Bad.Listener17", BadListener17::try_resource),
        Definition::Resource("Bad.Listener18", BadListener18::try_resource),
        Definition::Resource("Bad.Listener19", BadListener19::try_resource),
        Definition::Resource("Bad.Listener20", BadListener20::try_resource),
        Definition::Resource("Bad.Listener21", BadListener21::try_resource),
        Definition::Resource("Bad.Listener22", BadListener22::try_resource),
        Definition::Resource("Bad.Listener23", BadListener23::try_resource),
        Definition::Resource("Bad.ListenerNoRead", BadListenerNoRead::try_resource),
        Definition::Resource("Bad.Lonely", BadLonely::try_resource),
        Definition::Domain("Bad.OtherDomain", BadOtherDomain::try_domain),
        Definition::Domain("Bad.EmbedDomain", BadEmbedDomain::try_domain),
        Definition::Resource("Bad.InDomain", BadInDomain::try_resource),
        Definition::Resource("Bad.NotInDomain", BadNotInDomain::try_resource),
        Definition::Resource("Bad.JoinNotInDomain", BadJoinNotInDomain::try_resource),
        Definition::Domain("Bad.RelatedDomain", BadRelatedDomain::try_domain),
        Definition::Domain("Bad.InterfaceDomain", BadInterfaceDomain::try_domain),
        Definition::Domain("Bad.InterfaceDomainCalculation", BadInterfaceDomainCalculation::try_domain),
        Definition::Domain("Bad.PolicyDomain", BadPolicyDomain::try_domain),
    ]
}

domain! {
    pub BadDomain, name: "Bad.Domain", validate_config_inclusion?: false;
    resources {
        allow_unregistered? true
    }
}

resource! {
    pub BadAuthor, name: "Bad.Author", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :age, :integer, public?: true
        attribute :secret, :string
        attribute :code, :ci_string, public?: true
    }
    relationships {
        has_many :posts, BadPost, destination_attribute: :author_id
        belongs_to :boss, BadAuthor, public?: true
    }
    calculations {
        calculate :shout, :string, expr((name <> "!")), public?: true
    }
    aggregates {
        count :post_count, :posts, public?: true
    }
    identities {
        identity :unique_name, [:name]
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub BadPost, name: "Bad.Post", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :score, :integer, public?: true
    }
    relationships {
        belongs_to :author, BadAuthor, public?: true
        has_many :post_tags, BadPostTag, destination_attribute: :post_id
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub BadTag, name: "Bad.Tag", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, create: :*]
    }
}

resource! {
    pub BadPostTag, name: "Bad.PostTag", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :post, BadPost
        belongs_to :tag, BadTag
    }
    actions {
        defaults [:read, :destroy, create: :*]
    }
}

resource! {
    pub BadStay, name: "Bad.Stay", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :room, :string, public?: true
        attribute :author_id, :uuid, public?: true
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read, create: [:room]]
    }
}

resource! {
    pub BadEmbedded, name: "Bad.Embedded", data_layer: :embedded;
    attributes {
        attribute :street, :string, public?: true
    }
}

signals! {
    pub BadSignals, name: "Bad.Signals" {
        signal :created {
            argument :id, :uuid, allow_nil?: false
            argument :title, :string
        }
        signal :needs_more {
            argument :id, :uuid, allow_nil?: false
            argument :reason, :string, allow_nil?: false
            argument :level, :integer, allow_nil?: false, default: 1
        }
        signal :committed {
            phase :after_transaction
            argument :id, :uuid
        }
    }
}

resource! {
    pub BadReserved0, name: "Bad.Reserved0", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :__struct__, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReserved1, name: "Bad.Reserved1", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :__meta__, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReserved2, name: "Bad.Reserved2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :__metadata__, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReserved3, name: "Bad.Reserved3", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :__order__, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReserved4, name: "Bad.Reserved4", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :__lateral_join_source__, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReserved5, name: "Bad.Reserved5", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :calculations, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReserved6, name: "Bad.Reserved6", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :aggregates, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReserved7, name: "Bad.Reserved7", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :relationships, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReserved8, name: "Bad.Reserved8", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :as, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReservedStar, name: "Bad.ReservedStar", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :*, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReservedRelationship, name: "Bad.ReservedRelationship", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :aggregates, BadAuthor
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReservedHasMany, name: "Bad.ReservedHasMany", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :as, BadPost, destination_attribute: :author_id
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReservedCalculation, name: "Bad.ReservedCalculation", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :calculations, :string, expr("a")
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReservedAggregate, name: "Bad.ReservedAggregate", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :posts, BadPost, destination_attribute: :author_id
    }
    aggregates {
        count :relationships, :posts
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadReservedTwo, name: "Bad.ReservedTwo", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :as, :string
        attribute :calculations, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTwoAttributes, name: "Bad.TwoAttributes", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
        attribute :a, :integer
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadAttributeAndCalculation, name: "Bad.AttributeAndCalculation", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    calculations {
        calculate :a, :string, expr("x")
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadAttributeAndRelationship, name: "Bad.AttributeAndRelationship", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :author, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadThreeFields, name: "Bad.ThreeFields", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    calculations {
        calculate :a, :string, expr("x")
    }
    relationships {
        belongs_to :a, BadAuthor
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCalculationAndAggregate, name: "Bad.CalculationAndAggregate", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :posts, BadPost, destination_attribute: :author_id
    }
    calculations {
        calculate :a, :string, expr("x")
    }
    aggregates {
        count :a, :posts
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTwoTimestamps, name: "Bad.TwoTimestamps", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        timestamps()
        attribute :inserted_at, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadNilPrimaryKey, name: "Bad.NilPrimaryKey", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        attribute :id, :uuid, primary_key?: true
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadNilCompositeKey, name: "Bad.NilCompositeKey", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :b, :string, primary_key?: true
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadNoPrimaryKey, name: "Bad.NoPrimaryKey", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        attribute :a, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadNoFieldsWithRead, name: "Bad.NoFieldsWithRead", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadOnlyGeneric, name: "Bad.OnlyGeneric", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        action :ping, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
}

resource! {
    pub BadKeyNotRequired, name: "Bad.KeyNotRequired", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    resource {
        require_primary_key? false
    }
    attributes {
        attribute :a, :string
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadNoKeyWithoutActions, name: "Bad.NoKeyWithoutActions", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        attribute :a, :string
    }
}

resource! {
    pub BadBelongsToPrimaryKey, name: "Bad.BelongsToPrimaryKey", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    relationships {
        belongs_to :author, BadAuthor, primary_key?: true
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadBelongsToPrimaryKeyFine, name: "Bad.BelongsToPrimaryKeyFine", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    relationships {
        belongs_to :author, BadAuthor, primary_key?: true, allow_nil?: false
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCompositeSimple, name: "Bad.CompositeSimple", domain: BadDomain, data_layer: ::ash::data_layer::simple::Simple;
    attributes {
        uuid_primary_key :id
        attribute :b, :string, primary_key?: true, allow_nil?: false
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault0, name: "Bad.Default0", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :integer, default: "abc"
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault1, name: "Bad.Default1", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :integer, default: 1.5
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault2, name: "Bad.Default2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :boolean, default: "maybe"
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault3, name: "Bad.Default3", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :uuid, default: "nope"
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault4, name: "Bad.Default4", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :date, default: "2024-13-01"
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault5, name: "Bad.Default5", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :atom, constraints: [one_of: [:a, :b]], default: :c
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault6, name: "Bad.Default6", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string, constraints: [max_length: 2], default: "abc"
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault7, name: "Bad.Default7", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, {:array, :integer}, default: [1, "x"]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault8, name: "Bad.Default8", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, {:array, :integer}, default: 5
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault9, name: "Bad.Default9", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :decimal, default: "x"
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault10, name: "Bad.Default10", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :map, default: 5
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault11, name: "Bad.Default11", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :ci_string, default: 5
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault12, name: "Bad.Default12", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :utc_datetime, default: "yesterday"
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault13, name: "Bad.Default13", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :float, default: "1.2.3"
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault14, name: "Bad.Default14", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :url_encoded_binary, default: "$$"
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault15, name: "Bad.Default15", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :duration, default: "P"
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadDefault16, name: "Bad.Default16", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :union, constraints: [types: [a: [type: :integer], b: [type: :date]]], default: "x"
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadUpdateDefault, name: "Bad.UpdateDefault", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :integer, update_default: "abc"
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadArgumentDefault, name: "Bad.ArgumentDefault", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :read, primary?: true
        create :create {
            argument :a, :integer, default: "abc"
        }
    }
}

resource! {
    pub BadCalculationArgumentDefault, name: "Bad.CalculationArgumentDefault", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :c, :string, expr("a") {
            argument :a, :integer, default: "abc"
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadMetadataDefault, name: "Bad.MetadataDefault", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :read {
            primary? true
            metadata :a, :integer, default: "abc"
        }
    }
}

resource! {
    pub BadConstraint0, name: "Bad.Constraint0", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :integer, constraints: [min: "a"]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint1, name: "Bad.Constraint1", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :integer, constraints: [minimum: 1]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint2, name: "Bad.Constraint2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string, constraints: [max_length: -1]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint3, name: "Bad.Constraint3", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string, constraints: [max: 1, trim: true]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint4, name: "Bad.Constraint4", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string, constraints: [trim?: 1]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint5, name: "Bad.Constraint5", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :atom, constraints: [one_of: 5]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint6, name: "Bad.Constraint6", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :decimal, constraints: [precision: 0]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint7, name: "Bad.Constraint7", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :decimal, constraints: [max: "x"]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint8, name: "Bad.Constraint8", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :float, constraints: [greater_than: "x"]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint9, name: "Bad.Constraint9", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :date, constraints: [foo: 1]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint10, name: "Bad.Constraint10", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :boolean, constraints: [one_of: [true]]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint11, name: "Bad.Constraint11", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :utc_datetime, constraints: [precision: :minute]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint12, name: "Bad.Constraint12", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :union, constraints: [types: [a: [typ: :integer]]]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint13, name: "Bad.Constraint13", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :map, constraints: [fields: [a: [type: :nope]]]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint14, name: "Bad.Constraint14", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :map, constraints: [fields: [a: [allow_nil?: true]]]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint15, name: "Bad.Constraint15", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :struct, constraints: [fields: [a: [type: :string, foo: 1]]]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint16, name: "Bad.Constraint16", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :vector, constraints: [dimensions: 0]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint17, name: "Bad.Constraint17", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :vector, constraints: [dimension: 1]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint18, name: "Bad.Constraint18", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :ci_string, constraints: [casing: :none]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint19, name: "Bad.Constraint19", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :time, constraints: [precision: 3]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint20, name: "Bad.Constraint20", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :uuid, constraints: [min: 1]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint21, name: "Bad.Constraint21", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :tuple, constraints: [fields: 5]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint22, name: "Bad.Constraint22", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :keyword, constraints: [fields: [a: [type: :string, constraints: [max: 1]]]]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint23, name: "Bad.Constraint23", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :module, constraints: [behaviour: 5]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint24, name: "Bad.Constraint24", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :term, constraints: [a: 1]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint25, name: "Bad.Constraint25", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, {:array, :integer}, constraints: [items: [minimum: 1]]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint26, name: "Bad.Constraint26", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, {:array, :string}, constraints: [items: [max_length: "a"]]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint27, name: "Bad.Constraint27", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string, constraints: [default: 1]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint28, name: "Bad.Constraint28", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :integer, constraints: [source: :a]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint29, name: "Bad.Constraint29", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string, constraints: [min_length: 1, primary_key: true]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint30, name: "Bad.Constraint30", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :range, constraints: [inner_type: :string]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadConstraint31, name: "Bad.Constraint31", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :range, constraints: [inner: :integer]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadArgumentConstraint, name: "Bad.ArgumentConstraint", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :read, primary?: true
        action :a, :integer {
            argument :a, :integer, constraints: [minimum: 1]
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
}

resource! {
    pub BadReturnsConstraint, name: "Bad.ReturnsConstraint", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :read, primary?: true
        action :a, :integer {
            constraints [minimum: 1]
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
}

resource! {
    pub BadCalculationConstraint, name: "Bad.CalculationConstraint", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :c, :integer, expr(1), constraints: [minimum: 1]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadMetadataConstraint, name: "Bad.MetadataConstraint", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :read {
            primary? true
            metadata :a, :integer, constraints: [minimum: 1]
        }
    }
}

resource! {
    pub BadReadArgumentConstraint, name: "Bad.ReadArgumentConstraint", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :read, primary?: true
        read :other {
            argument :a, :integer, constraints: [min: "x"]
        }
    }
}

resource! {
    pub BadIdentityKey, name: "Bad.IdentityKey", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    identities {
        identity :unique, [:nope]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadIdentityKeys, name: "Bad.IdentityKeys", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    identities {
        identity :unique, [:id, :nope, :other]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadIdentityOnRelationship, name: "Bad.IdentityOnRelationship", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    identities {
        identity :unique, [:author]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadIdentityEager, name: "Bad.IdentityEager", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    identities {
        identity :unique, [:a], eager_check?: true
    }
    actions {
        defaults [create: :*]
    }
}

resource! {
    pub BadIdentityPre, name: "Bad.IdentityPre", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    identities {
        identity :unique, [:a], pre_check_with: BadDomain
        identity :other, [:id], pre_check?: true
    }
    actions {
        defaults [create: :*]
    }
}

resource! {
    pub BadIdentityEagerCalculation, name: "Bad.IdentityEagerCalculation", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :a, :string, expr("x")
    }
    identities {
        identity :unique, [:a], eager_check?: true
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadIdentityEagerCalculations, name: "Bad.IdentityEagerCalculations", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :a, :string, expr("x")
    }
    identities {
        identity :unique, [:a], eager_check?: true
        identity :other, [:a, :id], pre_check?: true
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadIdentityEagerNoDomain, name: "Bad.IdentityEagerNoDomain", data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    identities {
        identity :unique, [:a], eager_check?: true
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadIdentityPreNoDomain, name: "Bad.IdentityPreNoDomain", data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    identities {
        identity :unique, [:a], pre_check?: true
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTwoIdentities, name: "Bad.TwoIdentities", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    identities {
        identity :unique, [:a]
        identity :unique, [:id]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadEncryptedIdentity, name: "Bad.EncryptedIdentity", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :encrypted, sensitive?: true, constraints: [keys: ["0123456789abcdef0123456789abcdef"]]
    }
    identities {
        identity :unique, [:a]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadAcceptUnknown, name: "Bad.AcceptUnknown", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        create :create, accept: [:nope, :other]
    }
}

resource! {
    pub BadAcceptUnknownUpdate, name: "Bad.AcceptUnknownUpdate", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        update :update, accept: [:a, :nope]
    }
}

resource! {
    pub BadAcceptUnknownSoft, name: "Bad.AcceptUnknownSoft", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        destroy :destroy, accept: [:nope], soft?: true
    }
}

resource! {
    pub BadDefaultAcceptUnknown, name: "Bad.DefaultAcceptUnknown", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        default_accept [:nope]
        defaults [:read]
        create :create
    }
}

resource! {
    pub BadAcceptNotWritable, name: "Bad.AcceptNotWritable", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string, writable?: false
        attribute :b, :string, writable?: false
    }
    actions {
        defaults [:read]
        create :create, accept: [:a, :b]
        update :update, accept: [:a]
    }
}

resource! {
    pub BadAcceptId, name: "Bad.AcceptId", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read, create: [:id]]
    }
}

resource! {
    pub BadRequireNotAccepted, name: "Bad.RequireNotAccepted", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
        attribute :b, :string
    }
    actions {
        defaults [:read]
        create :create, accept: [:a], require_attributes: [:b]
    }
}

resource! {
    pub BadAllowNilNotAccepted, name: "Bad.AllowNilNotAccepted", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
        attribute :b, :string, allow_nil?: false
    }
    actions {
        defaults [:read]
        create :create, accept: [:a], allow_nil_input: [:b]
    }
}

resource! {
    pub BadDefaultsDestroyAccept, name: "Bad.DefaultsDestroyAccept", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read, destroy: [:id]]
    }
}

resource! {
    pub BadTwoPrimaryReads, name: "Bad.TwoPrimaryReads", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :a, primary?: true
        read :b, primary?: true
    }
}

resource! {
    pub BadTwoPrimaryCreate, name: "Bad.TwoPrimaryCreate", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        create :a, primary?: true
        create :b, primary?: true
    }
}

resource! {
    pub BadTwoPrimaryUpdate, name: "Bad.TwoPrimaryUpdate", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        update :a, primary?: true
        update :b, primary?: true
    }
}

resource! {
    pub BadTwoPrimaryDestroy, name: "Bad.TwoPrimaryDestroy", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        destroy :a, primary?: true
        destroy :b, primary?: true
    }
}

resource! {
    pub BadTwoPrimaryGeneric, name: "Bad.TwoPrimaryGeneric", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        action :a, :string {
            primary? true
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :b, :string {
            primary? true
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
}

resource! {
    pub BadSameActionName, name: "Bad.SameActionName", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        create :a
        update :a
    }
}

resource! {
    pub BadSameActionNameDefault, name: "Bad.SameActionNameDefault", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read, :destroy]
        read :read
    }
}

resource! {
    pub BadThreeActions, name: "Bad.ThreeActions", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        create :a
        update :a
        destroy :a
    }
}

resource! {
    pub BadSamePrimaryName, name: "Bad.SamePrimaryName", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        create :a
        create :a
    }
}

resource! {
    pub BadSameArgument, name: "Bad.SameArgument", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        create :a {
            argument :x, :string
            argument :x, :integer
        }
    }
}

resource! {
    pub BadGetByUnknown, name: "Bad.GetByUnknown", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        read :a, get_by: [:nope]
    }
}

resource! {
    pub BadGetByNotFilterable, name: "Bad.GetByNotFilterable", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string, filterable?: false
    }
    actions {
        defaults [:read]
        read :a, get_by: :a
    }
}

resource! {
    pub BadGetByCalculationNotFilterable, name: "Bad.GetByCalculationNotFilterable", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :c, :string, expr("x"), filterable?: false
    }
    actions {
        defaults [:read]
        read :a, get_by: [:c]
    }
}

resource! {
    pub BadGetByAggregateNotFilterable, name: "Bad.GetByAggregateNotFilterable", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :posts, BadPost, destination_attribute: :author_id
    }
    aggregates {
        count :c, :posts, filterable?: false
    }
    actions {
        defaults [:read]
        read :a, get_by: [:c]
    }
}

resource! {
    pub BadPaginationWithoutKind, name: "Bad.PaginationWithoutKind", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :read {
            primary? true
            pagination default_limit: 10
        }
    }
}

resource! {
    pub BadPaginationNeither, name: "Bad.PaginationNeither", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :read {
            primary? true
            pagination offset?: false, keyset?: false
        }
    }
}

resource! {
    pub BadFilterArgument, name: "Bad.FilterArgument", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        read :a {
            argument :x, :string
            argument :y, :string
            filter expr((id == ^arg(:nope)))
        }
    }
}

resource! {
    pub BadFilterArguments, name: "Bad.FilterArguments", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        read :a {
            filter expr(((id == ^arg(:nope)) or (id == ^arg(:other))))
        }
    }
}

resource! {
    pub BadPrimaryReadArguments, name: "Bad.PrimaryReadArguments", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :read {
            primary? true
            argument :a, :string
        }
    }
}

resource! {
    pub BadPrimaryReadFilter, name: "Bad.PrimaryReadFilter", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :read {
            primary? true
            filter expr(is_nil(id))
        }
    }
}

resource! {
    pub BadPrimaryReadPrepare, name: "Bad.PrimaryReadPrepare", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :read {
            primary? true
            prepare (support::stub("prepare", "Bad.Prepare", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
}

resource! {
    pub BadPrimaryReadAll, name: "Bad.PrimaryReadAll", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :read {
            primary? true
            argument :a, :string
            filter expr((id == ^arg(:a)))
            prepare (support::stub("prepare", "Bad.Prepare", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
}

resource! {
    pub BadPrimaryReadSilent, name: "Bad.PrimaryReadSilent", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
    attributes {
        uuid_primary_key :id
    }
    actions {
        read :read {
            primary? true
            argument :a, :string
            filter expr((id == ^arg(:a)))
            prepare (support::stub("prepare", "Bad.Prepare", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
}

resource! {
    pub BadNotAtomicChange, name: "Bad.NotAtomicChange", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        update :a {
            change (support::stub("change", "Bad.Unsafe", support::keyword(Value::list([] as [Value; 0])), &["change"]))
        }
    }
}

resource! {
    pub BadNotAtomicChanges, name: "Bad.NotAtomicChanges", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        update :a {
            change (support::stub("change", "Bad.Unsafe", support::keyword(Value::list([] as [Value; 0])), &["change"]))
            change (support::stub("change", "Bad.Atomic", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
            change |changeset, _| changeset
            change (support::stub("change", "Bad.Unsafe", support::keyword(Value::list([] as [Value; 0])), &["change"]))
            validate (support::stub("validate", "Bad.UnsafeValidation", support::keyword(Value::list([] as [Value; 0])), &["validate"]))
        }
    }
}

resource! {
    pub BadNotAtomicWhere, name: "Bad.NotAtomicWhere", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        update :a {
            change (support::stub("change", "Bad.Atomic", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"])), where: [(support::stub("validate", "Bad.UnsafeValidation", support::keyword(Value::list([] as [Value; 0])), &["validate"]))]
        }
    }
}

resource! {
    pub BadNotAtomicDestroy, name: "Bad.NotAtomicDestroy", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        destroy :a {
            change (support::stub("change", "Bad.Unsafe", support::keyword(Value::list([] as [Value; 0])), &["change"]))
        }
    }
}

resource! {
    pub BadNotAtomicManual, name: "Bad.NotAtomicManual", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        update :a {
            manual (support::stub("manual", "Bad.Updater", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
}

resource! {
    pub BadNotAtomicGlobal, name: "Bad.NotAtomicGlobal", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    changes {
        change (support::stub("change", "Bad.Unsafe", support::keyword(Value::list([] as [Value; 0])), &["change"]))
    }
    validations {
        validate (support::stub("validate", "Bad.UnsafeValidation", support::keyword(Value::list([] as [Value; 0])), &["validate"]))
    }
    actions {
        defaults [:read, :destroy, create: [], update: []]
        update :a
    }
}

resource! {
    pub BadNotAtomicAttribute, name: "Bad.NotAtomicAttribute", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, BadEmbedded, public?: true
        attribute :b, {:array, :string}, public?: true
        attribute :c, {:array, {:array, :string}}, public?: true
        attribute :d, {:array, BadEmbedded}, public?: true
    }
    actions {
        defaults [:read]
        update :a, accept: :*
    }
}

resource! {
    pub BadNotAtomicAllowed, name: "Bad.NotAtomicAllowed", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            change (support::stub("change", "Bad.Unsafe", support::keyword(Value::list([] as [Value; 0])), &["change"]))
        }
    }
}

resource! {
    pub BadNotAtomicManage, name: "Bad.NotAtomicManage", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            argument :author, :map
            change manage_relationship(:author, type: :append)
        }
    }
}

resource! {
    pub BadBelongsToDestination, name: "Bad.BelongsToDestination", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor, destination_attribute: :nope
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadBelongsToSource, name: "Bad.BelongsToSource", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor, define_attribute?: false
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadHasManyDestination, name: "Bad.HasManyDestination", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :posts, BadPost
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadHasManySource, name: "Bad.HasManySource", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :posts, BadPost, destination_attribute: :author_id, source_attribute: :nope
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadHasOneDestination, name: "Bad.HasOneDestination", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_one :post, BadPost, destination_attribute: :nope
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadHasManyUnchecked, name: "Bad.HasManyUnchecked", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :posts, BadPost, destination_attribute: :nope, validate_destination_attribute?: false
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadManyToManyNoThrough, name: "Bad.ManyToManyNoThrough", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        many_to_many :tags, BadTag
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadManyToManyWrongJoin, name: "Bad.ManyToManyWrongJoin", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        many_to_many :tags, BadTag, join_relationship: :nope
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadManyToManySourceOnJoin, name: "Bad.ManyToManySourceOnJoin", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        many_to_many :tags, BadTag, through: BadPostTag, destination_attribute_on_join_resource: :tag_id
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadManyToManyDestinationOnJoin, name: "Bad.ManyToManyDestinationOnJoin", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        many_to_many :tags, BadTag, through: BadPostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :nope
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadManyToManySource, name: "Bad.ManyToManySource", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        many_to_many :tags, BadTag, through: BadPostTag, source_attribute: :nope, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadManyToManyDestination, name: "Bad.ManyToManyDestination", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        many_to_many :tags, BadTag, through: BadPostTag, destination_attribute: :nope, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadIncompatibleTypes, name: "Bad.IncompatibleTypes", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :author_id, :integer
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadIncompatibleTypes2, name: "Bad.IncompatibleTypes2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :posts, BadPost, destination_attribute: :title
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCompatibleTypes, name: "Bad.CompatibleTypes", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :author_id, :string
    }
    relationships {
        belongs_to :author, BadAuthor, destination_attribute: :code
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadThroughUnknown, name: "Bad.ThroughUnknown", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :posts, BadPost, destination_attribute: :author_id
        has_many :tags, BadTag, through: [:posts, :nope]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadThroughUnknownFirst, name: "Bad.ThroughUnknownFirst", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :tags, BadTag, through: [:nope]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadThroughDestination, name: "Bad.ThroughDestination", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :posts, BadPost, destination_attribute: :author_id
        has_many :tags, BadTag, through: [:posts, :author]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadThroughSimple, name: "Bad.ThroughSimple", domain: BadDomain, data_layer: ::ash::data_layer::simple::Simple;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :posts, BadPost, destination_attribute: :author_id
        has_one :boss, BadAuthor, through: [:posts, :author]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadEncryptedKey, name: "Bad.EncryptedKey", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :author_id, :encrypted, sensitive?: true, constraints: [keys: ["0123456789abcdef0123456789abcdef"]]
    }
    relationships {
        belongs_to :author, BadAuthor, define_attribute?: false
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadAggregateField, name: "Bad.AggregateField", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :posts, BadPost, destination_attribute: :author_id
    }
    aggregates {
        sum :a, :posts, :nope
        first :b, :posts, :author
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadAggregatePath, name: "Bad.AggregatePath", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    aggregates {
        count :a, :nope
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadAggregateDeepPath, name: "Bad.AggregateDeepPath", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :posts, BadPost, destination_attribute: :author_id
    }
    aggregates {
        count :a, [:posts, :nope]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadAggregateUnrelatedField, name: "Bad.AggregateUnrelatedField", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    aggregates {
        sum :a, BadPost, :nope
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadAggregateSimple, name: "Bad.AggregateSimple", domain: BadDomain, data_layer: ::ash::data_layer::simple::Simple;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :posts, BadPost, destination_attribute: :author_id
    }
    aggregates {
        count :a, :posts
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadAggregateUnrelatedSimple, name: "Bad.AggregateUnrelatedSimple", domain: BadDomain, data_layer: ::ash::data_layer::simple::Simple;
    attributes {
        uuid_primary_key :id
    }
    aggregates {
        count :a, BadPost
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCalculationArgumentAs, name: "Bad.CalculationArgumentAs", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :c, :string, expr("a") {
            argument :as, :integer
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCalculationLoad, name: "Bad.CalculationLoad", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :c, :string, expr(id), load: [:id]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCalculationLoadModule, name: "Bad.CalculationLoadModule", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :c, :string, (support::stub("calculate", "Bad.Calc", support::keyword(Value::list([] as [Value; 0])), &["calculate"])), load: [:id]
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCalculationAuto, name: "Bad.CalculationAuto", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :c, :auto, (support::stub("calculate", "Bad.Calc", support::keyword(Value::list([] as [Value; 0])), &["calculate"]))
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCalculationAutoCycle, name: "Bad.CalculationAutoCycle", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :c, :auto, expr(d)
        calculate :d, :auto, expr(c)
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCalculationAutoSelf, name: "Bad.CalculationAutoSelf", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :c, :auto, expr(c)
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCalculationAutoUnknown, name: "Bad.CalculationAutoUnknown", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :c, :auto, expr(nope)
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTenantNoAttribute, name: "Bad.TenantNoAttribute", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    multitenancy {
        strategy :attribute
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTenantUnknown, name: "Bad.TenantUnknown", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    multitenancy {
        strategy :attribute
        attribute :org
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTenantContextSimple, name: "Bad.TenantContextSimple", domain: BadDomain, data_layer: ::ash::data_layer::simple::Simple;
    attributes {
        uuid_primary_key :id
    }
    multitenancy {
        strategy :context
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTenantContext, name: "Bad.TenantContext", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    multitenancy {
        strategy :context
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalSimple, name: "Bad.TemporalSimple", domain: BadDomain, data_layer: ::ash::data_layer::simple::Simple;
    attributes {
        uuid_primary_key :id
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalType, name: "Bad.TemporalType", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :valid_at, :string
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalInner, name: "Bad.TemporalInner", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :valid_at, :range, constraints: [inner_type: :integer]
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalBounds, name: "Bad.TemporalBounds", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec]
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalBounds2, name: "Bad.TemporalBounds2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: false], upper: [inclusive?: false]]
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalBounds3, name: "Bad.TemporalBounds3", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: true]]
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalNil, name: "Bad.TemporalNil", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: true], upper: [inclusive?: false]]
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalLimit, name: "Bad.TemporalLimit", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: true, limit: 5], upper: [inclusive?: false]], allow_nil?: false
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalResolution, name: "Bad.TemporalResolution", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: true], upper: [inclusive?: false], resolution: :second], allow_nil?: false
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalFine, name: "Bad.TemporalFine", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: true], upper: [inclusive?: false]], allow_nil?: false
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalAccepted, name: "Bad.TemporalAccepted", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: true], upper: [inclusive?: false]], allow_nil?: false, public?: true
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read, create: :*]
        update :update, accept: [:valid_at]
    }
}

resource! {
    pub BadTemporalKeysMissing, name: "Bad.TemporalKeysMissing", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :stays, BadStay, destination_attribute: :author_id
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalKeysWrong, name: "Bad.TemporalKeysWrong", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :stays, BadStay, destination_attribute: :author_id, temporal_keys: {:valid_at, :valid_at}
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalKeysFine, name: "Bad.TemporalKeysFine", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :stays, BadStay, destination_attribute: :author_id, temporal_keys: {nil, :valid_at}
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalKeysSource, name: "Bad.TemporalKeysSource", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    temporal {
        strategy :context
        attribute :during
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTemporalKeysNeedless, name: "Bad.TemporalKeysNeedless", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor, temporal_keys: {:a, :b}
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadTargetAttribute, name: "Bad.TargetAttribute", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    resource {
        atomic_validation_default_target_attribute :nope
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadManageNoArgument, name: "Bad.ManageNoArgument", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
        has_many :posts, BadPost, destination_attribute: :author_id
        has_many :through_authors, BadAuthor, through: [:posts, :author]
        many_to_many :tags, BadTag, through: BadPostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
    }
    actions {
        defaults [:read]
        create :a {
            argument :author, :map
            argument :posts, {:array, :map}
            change manage_relationship(:nope, :author, type: :append)
        }
    }
}

resource! {
    pub BadManageNoArgument2, name: "Bad.ManageNoArgument2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
        has_many :posts, BadPost, destination_attribute: :author_id
        has_many :through_authors, BadAuthor, through: [:posts, :author]
        many_to_many :tags, BadTag, through: BadPostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
    }
    actions {
        defaults [:read]
        create :a {
            argument :author, :map
            argument :posts, {:array, :map}
            change manage_relationship(:tags, type: :append)
        }
    }
}

resource! {
    pub BadManageNoRelationship, name: "Bad.ManageNoRelationship", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
        has_many :posts, BadPost, destination_attribute: :author_id
        has_many :through_authors, BadAuthor, through: [:posts, :author]
        many_to_many :tags, BadTag, through: BadPostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
    }
    actions {
        defaults [:read]
        create :a {
            argument :author, :map
            argument :posts, {:array, :map}
            change manage_relationship(:author, :nope, type: :append)
        }
    }
}

resource! {
    pub BadManageThrough, name: "Bad.ManageThrough", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
        has_many :posts, BadPost, destination_attribute: :author_id
        has_many :through_authors, BadAuthor, through: [:posts, :author]
        many_to_many :tags, BadTag, through: BadPostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
    }
    actions {
        defaults [:read]
        create :a {
            argument :author, :map
            argument :posts, {:array, :map}
            change manage_relationship(:posts, :through_authors, type: :append)
        }
    }
}

resource! {
    pub BadManageAction, name: "Bad.ManageAction", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
        has_many :posts, BadPost, destination_attribute: :author_id
        has_many :through_authors, BadAuthor, through: [:posts, :author]
        many_to_many :tags, BadTag, through: BadPostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
    }
    actions {
        defaults [:read]
        create :a {
            argument :author, :map
            argument :posts, {:array, :map}
            change manage_relationship(:posts, on_match: {:update, :nope})
        }
    }
}

resource! {
    pub BadManageAction2, name: "Bad.ManageAction2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
        has_many :posts, BadPost, destination_attribute: :author_id
        has_many :through_authors, BadAuthor, through: [:posts, :author]
        many_to_many :tags, BadTag, through: BadPostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
    }
    actions {
        defaults [:read]
        create :a {
            argument :author, :map
            argument :posts, {:array, :map}
            change manage_relationship(:posts, on_no_match: {:create, :nope})
        }
    }
}

resource! {
    pub BadManageAction3, name: "Bad.ManageAction3", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
        has_many :posts, BadPost, destination_attribute: :author_id
        has_many :through_authors, BadAuthor, through: [:posts, :author]
        many_to_many :tags, BadTag, through: BadPostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
    }
    actions {
        defaults [:read]
        create :a {
            argument :author, :map
            argument :posts, {:array, :map}
            change manage_relationship(:posts, on_missing: {:destroy, :nope})
        }
    }
}

resource! {
    pub BadManageAction4, name: "Bad.ManageAction4", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
        has_many :posts, BadPost, destination_attribute: :author_id
        has_many :through_authors, BadAuthor, through: [:posts, :author]
        many_to_many :tags, BadTag, through: BadPostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
    }
    actions {
        defaults [:read]
        create :a {
            argument :author, :map
            argument :posts, {:array, :map}
            change manage_relationship(:posts, :tags, on_lookup: {:relate, :nope})
        }
    }
}

resource! {
    pub BadManageIdentity, name: "Bad.ManageIdentity", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
        has_many :posts, BadPost, destination_attribute: :author_id
        has_many :through_authors, BadAuthor, through: [:posts, :author]
        many_to_many :tags, BadTag, through: BadPostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
    }
    actions {
        defaults [:read]
        create :a {
            argument :author, :map
            argument :posts, {:array, :map}
            change manage_relationship(:author, use_identities: [:nope], type: :append)
        }
    }
}

resource! {
    pub BadInterfaceNotAccepted, name: "Bad.InterfaceNotAccepted", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define :create, args: [:hidden]
    }
}

resource! {
    pub BadInterfaceNotInput, name: "Bad.InterfaceNotInput", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define :create, args: [:nope, :other]
    }
}

resource! {
    pub BadInterfaceBoth, name: "Bad.InterfaceBoth", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define :make, action: :create, args: [:title, :hidden, :nope]
    }
}

resource! {
    pub BadInterfaceReadArgs, name: "Bad.InterfaceReadArgs", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define :search, args: [:text, :nope]
    }
}

resource! {
    pub BadInterfaceReadAttribute, name: "Bad.InterfaceReadAttribute", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define :search, args: [:title]
    }
}

resource! {
    pub BadInterfaceGeneric, name: "Bad.InterfaceGeneric", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define :ping, args: [:title]
    }
}

resource! {
    pub BadInterfaceGenericNope, name: "Bad.InterfaceGenericNope", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define :ping, args: [:nope]
    }
}

resource! {
    pub BadInterfaceOptionalRequired, name: "Bad.InterfaceOptionalRequired", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define :create, args: [optional: :title]
    }
}

resource! {
    pub BadInterfaceOptionalNope, name: "Bad.InterfaceOptionalNope", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define :rename, args: [optional: :nope]
    }
}

resource! {
    pub BadInterfaceCustomInput, name: "Bad.InterfaceCustomInput", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define :rename {
            args [:who]
            custom_input :who, :string
        }
    }
}

resource! {
    pub BadInterfaceTwo, name: "Bad.InterfaceTwo", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define :rename, args: [:nope]
        define :create, args: [:nope]
    }
}

resource! {
    pub BadInterfaceCalculation, name: "Bad.InterfaceCalculation", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define_calculation :c, args: [:nope]
    }
}

resource! {
    pub BadInterfaceCalculation2, name: "Bad.InterfaceCalculation2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define_calculation :c, args: [arg: :title, ref: :arg, optional: :nope, {:optional, {:arg, :nope}, 5}, :arg, :title, :_record]
    }
}

resource! {
    pub BadInterfaceCalculationNope, name: "Bad.InterfaceCalculationNope", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
    }
    calculations {
        calculate :c, :string, expr("x") {
            argument :arg, :string
        }
    }
    actions {
        defaults [:read, create: [:title]]
        read :search {
            argument :text, :string, allow_nil?: false
        }
        update :rename {
            accept [:title]
            argument :reason, :string
        }
        action :ping, :string {
            argument :name, :string
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    code_interface {
        define_calculation :nope
    }
}

resource! {
    pub BadValidation0, name: "Bad.Validation0", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate attribute_equals(:nope, 1)
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadGlobalValidation0, name: "Bad.GlobalValidation0", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    validations {
        validate attribute_equals(:nope, 1)
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation1, name: "Bad.Validation1", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate attribute_equals(:reason, 1)
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadGlobalValidation1, name: "Bad.GlobalValidation1", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    validations {
        validate attribute_equals(:reason, 1)
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadWhere1, name: "Bad.Where1", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            change set_attribute(:status, :a), where: [attribute_equals(:reason, 1)]
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation2, name: "Bad.Validation2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate attribute_equals(:extra, 1)
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation3, name: "Bad.Validation3", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate attribute_equals(:shared, 1)
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadGlobalValidation3, name: "Bad.GlobalValidation3", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    validations {
        validate attribute_equals(:shared, 1)
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation4, name: "Bad.Validation4", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate attribute_does_not_equal(:reason, 1)
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation5, name: "Bad.Validation5", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate attribute_in(:reason, [1])
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation6, name: "Bad.Validation6", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate data_one_of(:reason, [1])
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadGlobalValidation6, name: "Bad.GlobalValidation6", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    validations {
        validate data_one_of(:reason, [1])
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation7, name: "Bad.Validation7", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate data_one_of(:extra, [1])
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation8, name: "Bad.Validation8", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate data_one_of(:nope, [1])
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation9, name: "Bad.Validation9", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate argument_equals(:nope, 1)
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadGlobalValidation9, name: "Bad.GlobalValidation9", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    validations {
        validate argument_equals(:nope, 1)
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation10, name: "Bad.Validation10", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate argument_equals(:status, 1)
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadGlobalValidation10, name: "Bad.GlobalValidation10", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    validations {
        validate argument_equals(:status, 1)
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadWhere10, name: "Bad.Where10", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            change set_attribute(:status, :a), where: [argument_equals(:status, 1)]
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation11, name: "Bad.Validation11", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate argument_equals(:extra, 1)
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadGlobalValidation11, name: "Bad.GlobalValidation11", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    validations {
        validate argument_equals(:extra, 1)
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation12, name: "Bad.Validation12", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate argument_does_not_equal(:status, 1)
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation13, name: "Bad.Validation13", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate argument_in(:status, [1])
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation14, name: "Bad.Validation14", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate argument_in(:shared, [1])
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation15, name: "Bad.Validation15", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate any([attribute_equals(:nope, 1), argument_equals(:nope, 1)])
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadGlobalValidation15, name: "Bad.GlobalValidation15", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    validations {
        validate any([attribute_equals(:nope, 1), argument_equals(:nope, 1)])
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation16, name: "Bad.Validation16", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate all([attribute_equals(:status, 1), argument_equals(:status, 1)])
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadValidation17, name: "Bad.Validation17", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate negate(attribute_equals(:reason, 1))
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadWhere17, name: "Bad.Where17", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            change set_attribute(:status, :a), where: [negate(attribute_equals(:reason, 1))]
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadGlobalValidationOn, name: "Bad.GlobalValidationOn", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    validations {
        validate argument_equals(:reason, 1), on: [:destroy]
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadGlobalValidationTwo, name: "Bad.GlobalValidationTwo", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom, public?: true
    }
    validations {
        validate argument_equals(:nope, 1)
        validate attribute_in(:other, [1])
    }
    actions {
        defaults [:read]
        create :create {
            accept [:status]
            argument :reason, :string
            validate attribute_equals(:nope, 1)
        }
        create :other {
            argument :extra, :string
            argument :shared, :string
        }
        create :third {
            argument :shared, :string
        }
    }
}

resource! {
    pub BadPipelineUnknown, name: "Bad.PipelineUnknown", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
        create :a {
            pipe_through [:nope]
        }
    }
}

resource! {
    pub BadPipelineUnknownRead, name: "Bad.PipelineUnknownRead", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    pipelines {
        pipeline :audit {
            change (support::stub("change", "Bad.Unsafe", support::keyword(Value::list([] as [Value; 0])), &["change"]))
        }
    }
    actions {
        defaults [:read]
        read :a {
            pipe_through [:audit, :nope]
        }
    }
}

resource! {
    pub BadPipelineValidation, name: "Bad.PipelineValidation", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom
    }
    pipelines {
        pipeline :audit {
            validate attribute_equals(:nope, 1)
        }
    }
    actions {
        defaults [:read]
        create :a {
            pipe_through [:audit]
        }
    }
}

resource! {
    pub BadPipelineSupports, name: "Bad.PipelineSupports", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :status, :atom
    }
    pipelines {
        pipeline :audit {
            validate (support::stub("validate", "Bad.UnsafeValidation", support::keyword(Value::list([] as [Value; 0])), &["validate"]))
            prepare (support::stub("prepare", "Bad.Prepare", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
    actions {
        defaults [:read]
        read :a {
            pipe_through [:audit]
        }
    }
}

resource! {
    pub BadPipelineSupports2, name: "Bad.PipelineSupports2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    pipelines {
        pipeline :audit {
            prepare (support::stub("prepare", "Bad.Prepare", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
    actions {
        defaults [:read]
        action :a, :string {
            pipe_through [:audit]
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
}

resource! {
    pub BadTwoPipelines, name: "Bad.TwoPipelines", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    pipelines {
        pipeline :audit {
            change (support::stub("change", "Bad.Unsafe", support::keyword(Value::list([] as [Value; 0])), &["change"]))
        }
        pipeline :audit {
            change (support::stub("change", "Bad.Atomic", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadChange0, name: "Bad.Change0", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change set_attribute(:nope, 1)
        }
    }
}

resource! {
    pub BadChange1, name: "Bad.Change1", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change increment(:id, amount: "a")
        }
    }
}

resource! {
    pub BadChange2, name: "Bad.Change2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change increment(:id, foo: 1)
        }
    }
}

resource! {
    pub BadChange3, name: "Bad.Change3", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change set_attribute(:id, 1, foo: 2)
        }
    }
}

resource! {
    pub BadChange4, name: "Bad.Change4", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change atomic_update(:id, 1, foo: 2)
        }
    }
}

resource! {
    pub BadChange5, name: "Bad.Change5", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change cascade_destroy(:nope)
        }
    }
}

resource! {
    pub BadChange6, name: "Bad.Change6", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change cascade_update(:nope)
        }
    }
}

resource! {
    pub BadChange7, name: "Bad.Change7", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change cascade_destroy(:author, foo: 1)
        }
    }
}

resource! {
    pub BadChange8, name: "Bad.Change8", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change relate_actor(:nope)
        }
    }
}

resource! {
    pub BadChange9, name: "Bad.Change9", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change relate_actor(:author, foo: 1)
        }
    }
}

resource! {
    pub BadChange10, name: "Bad.Change10", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change get_and_lock(:for_update, foo: 1)
        }
    }
}

resource! {
    pub BadChange11, name: "Bad.Change11", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change prevent_change(:nope)
        }
    }
}

resource! {
    pub BadChange12, name: "Bad.Change12", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change optimistic_lock(:nope)
        }
    }
}

resource! {
    pub BadChange13, name: "Bad.Change13", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change select([:nope])
        }
    }
}

resource! {
    pub BadChange14, name: "Bad.Change14", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change ensure_selected([:nope])
        }
    }
}

resource! {
    pub BadChange15, name: "Bad.Change15", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change load([:nope])
        }
    }
}

resource! {
    pub BadChange16, name: "Bad.Change16", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change manage_relationship(:author, type: :nope)
        }
    }
}

resource! {
    pub BadChange17, name: "Bad.Change17", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change manage_relationship(:author, foo: 1)
        }
    }
}

resource! {
    pub BadChange18, name: "Bad.Change18", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change cascade_destroy(:author, action: 5)
        }
    }
}

resource! {
    pub BadChange19, name: "Bad.Change19", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change relate_actor(:author, allow_nil?: 1)
        }
    }
}

resource! {
    pub BadChange20, name: "Bad.Change20", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change set_new_attribute(:nope, 1)
        }
    }
}

resource! {
    pub BadChange21, name: "Bad.Change21", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    actions {
        defaults [:read]
        update :a {
            require_atomic? false
            argument :author, :map
            change update_change(:nope, |value| value)
        }
    }
}

resource! {
    pub BadValidationOption0, name: "Bad.ValidationOption0", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate string_length(:a)
        }
    }
}

resource! {
    pub BadValidationOption1, name: "Bad.ValidationOption1", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate string_length(:a, foo: 1)
        }
    }
}

resource! {
    pub BadValidationOption2, name: "Bad.ValidationOption2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate string_length(:a, min: "x")
        }
    }
}

resource! {
    pub BadValidationOption3, name: "Bad.ValidationOption3", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate numericality(:a)
        }
    }
}

resource! {
    pub BadValidationOption4, name: "Bad.ValidationOption4", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate numericality(:a, foo: 1)
        }
    }
}

resource! {
    pub BadValidationOption5, name: "Bad.ValidationOption5", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate compare(:a)
        }
    }
}

resource! {
    pub BadValidationOption6, name: "Bad.ValidationOption6", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate compare(:a, foo: 1)
        }
    }
}

resource! {
    pub BadValidationOption7, name: "Bad.ValidationOption7", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate compare(:nope, greater_than: 1)
        }
    }
}

resource! {
    pub BadValidationOption8, name: "Bad.ValidationOption8", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate present(:nope)
        }
    }
}

resource! {
    pub BadValidationOption9, name: "Bad.ValidationOption9", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate present([:a], at_least: "x")
        }
    }
}

resource! {
    pub BadValidationOption10, name: "Bad.ValidationOption10", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate present([:a], foo: 1)
        }
    }
}

resource! {
    pub BadValidationOption11, name: "Bad.ValidationOption11", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate absent([:a], exactly: -1)
        }
    }
}

resource! {
    pub BadValidationOption12, name: "Bad.ValidationOption12", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate changing(:nope)
        }
    }
}

resource! {
    pub BadValidationOption13, name: "Bad.ValidationOption13", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate changing(:a, foo: 1)
        }
    }
}

resource! {
    pub BadValidationOption14, name: "Bad.ValidationOption14", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate confirm(:a, :nope)
        }
    }
}

resource! {
    pub BadValidationOption15, name: "Bad.ValidationOption15", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate confirm(:nope, :a)
        }
    }
}

resource! {
    pub BadValidationOption16, name: "Bad.ValidationOption16", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate match(:a, "a(")
        }
    }
}

resource! {
    pub BadValidationOption17, name: "Bad.ValidationOption17", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate one_of(:a, 5)
        }
    }
}

resource! {
    pub BadValidationOption18, name: "Bad.ValidationOption18", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate one_of(:nope, [1])
        }
    }
}

resource! {
    pub BadValidationOption19, name: "Bad.ValidationOption19", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate byte_size(:a, min: -1)
        }
    }
}

resource! {
    pub BadValidationOption20, name: "Bad.ValidationOption20", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate action_is(:nope)
        }
    }
}

resource! {
    pub BadValidationOption21, name: "Bad.ValidationOption21", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate required([:nope])
        }
    }
}

resource! {
    pub BadValidationOption22, name: "Bad.ValidationOption22", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read]
        create :a {
            validate string_length(:a, min: 5, max: 1)
        }
    }
}

resource! {
    pub BadPoliciesOnlyExtension, name: "Bad.PoliciesOnlyExtension", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    policies {
        policy always() {
            authorize_if always()
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadPolicyEmpty, name: "Bad.PolicyEmpty", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {}
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadPolicyGroupEmpty, name: "Bad.PolicyGroupEmpty", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy_group always() {}
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadPolicyGroupBypass, name: "Bad.PolicyGroupBypass", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy_group always() {
            bypass always() {
                authorize_if always()
            }
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadBypassForbids, name: "Bad.BypassForbids", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        bypass always() {
            forbid_if always()
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadBypassForbidsUnless, name: "Bad.BypassForbidsUnless", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        bypass always() {
            forbid_unless always()
            forbid_if never()
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadFieldPolicyMissing, name: "Bad.FieldPolicyMissing", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    field_policies {
        field_policy :a {
            authorize_if always()
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadFieldPolicyUnknown, name: "Bad.FieldPolicyUnknown", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    field_policies {
        field_policy [:a, :nope] {
            authorize_if always()
        }
        field_policy :* {
            authorize_if always()
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadFieldPolicyKey, name: "Bad.FieldPolicyKey", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    field_policies {
        field_policy :id {
            authorize_if always()
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadFieldPolicyPrivate, name: "Bad.FieldPolicyPrivate", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    field_policies {
        field_policy [:a, :b, :hidden] {
            authorize_if always()
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadFieldPolicyInclude, name: "Bad.FieldPolicyInclude", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    field_policies {
        private_fields :include
        field_policy [:a, :b] {
            authorize_if always()
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadFieldPolicyEmpty, name: "Bad.FieldPolicyEmpty", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    field_policies {
        field_policy :* {}
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadFieldPolicyNoRead, name: "Bad.FieldPolicyNoRead", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    field_policies {
        field_policy :* {
            authorize_if always()
        }
    }
    actions {
        defaults [create: :*]
    }
}

resource! {
    pub BadCheck0, name: "Bad.Check0", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if relates_to_actor_via(:nope)
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCheck1, name: "Bad.Check1", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if relating_to_actor(:nope)
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCheck2, name: "Bad.Check2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if changing_attributes(:nope)
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCheck3, name: "Bad.Check3", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if changing_attributes(nope: [to: 1])
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCheck4, name: "Bad.Check4", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if action(:nope)
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCheck5, name: "Bad.Check5", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if action_type(:nope)
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCheck6, name: "Bad.Check6", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if can_read(:nope)
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCheck7, name: "Bad.Check7", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if selecting(:nope)
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCheck8, name: "Bad.Check8", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if loading(:nope)
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCheck9, name: "Bad.Check9", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if filtering_on(:nope)
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCheck10, name: "Bad.Check10", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if changing_relationship(:nope)
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCheck11, name: "Bad.Check11", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if accessing_from(BadPost, :nope)
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCheck12, name: "Bad.Check12", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if relates_to_actor_via(:author, foo: 1)
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadCheck13, name: "Bad.Check13", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :a, :string, public?: true
        attribute :b, :string, public?: true
        attribute :hidden, :string
    }
    relationships {
        belongs_to :author, BadAuthor
    }
    policies {
        policy always() {
            authorize_if actor_attribute_equals(:a, 1)
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub BadPubSubNoAction, name: "Bad.PubSubNoAction", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read, create: []]
        action :ping, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    pub_sub {
        module (support::Broker)
        prefix "post"
        publish :nope, ["a"]
    }
}

resource! {
    pub BadPubSubGeneric, name: "Bad.PubSubGeneric", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read, create: []]
        action :ping, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    pub_sub {
        module (support::Broker)
        prefix "post"
        publish :ping, ["a"]
    }
}

resource! {
    pub BadPubSubRead, name: "Bad.PubSubRead", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read, create: []]
        action :ping, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    pub_sub {
        module (support::Broker)
        prefix "post"
        publish :read, ["a"]
    }
}

resource! {
    pub BadPubSubTransform, name: "Bad.PubSubTransform", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read, create: []]
        action :ping, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    pub_sub {
        module (support::Broker)
        prefix "post"
        publish :create, ["a"], transform: :nope
    }
}

resource! {
    pub BadPubSubTransformAll, name: "Bad.PubSubTransformAll", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read, create: []]
        action :ping, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    pub_sub {
        module (support::Broker)
        prefix "post"
        publish_all :update, ["a"], transform: :nope
    }
}

resource! {
    pub BadPubSubOnlyExtension, name: "Bad.PubSubOnlyExtension", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read, create: []]
        action :ping, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    pub_sub {
        module (support::Broker)
        prefix "post"
        publish :create, ["a"]
    }
}

resource! {
    pub BadPubSubTopicField, name: "Bad.PubSubTopicField", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
    attributes {
        uuid_primary_key :id
        attribute :a, :string
    }
    actions {
        defaults [:read, create: []]
        action :ping, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    pub_sub {
        module (support::Broker)
        prefix "post"
        publish :create, ["a", :nope]
    }
}

resource! {
    pub BadEmitUnknown, name: "Bad.EmitUnknown", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :a {
            emit BadSignals, :nope
        }
    }
}

resource! {
    pub BadEmitPhase, name: "Bad.EmitPhase", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :a {
            emit BadSignals, :committed
        }
    }
}

resource! {
    pub BadEmitDynamic, name: "Bad.EmitDynamic", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :a {
            emit BadSignals, :created, dynamic?: true, fields: [title: :title]
        }
    }
}

resource! {
    pub BadEmitDynamicValues, name: "Bad.EmitDynamicValues", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :a {
            emit BadSignals, :created, dynamic?: true, values: [title: 1]
        }
    }
}

resource! {
    pub BadEmitDynamicWhere, name: "Bad.EmitDynamicWhere", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :a {
            emit BadSignals, :created, dynamic?: true, where: [present(:title)]
        }
    }
}

resource! {
    pub BadEmitField, name: "Bad.EmitField", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :a {
            emit BadSignals, :created, fields: [nope: :title]
        }
    }
}

resource! {
    pub BadEmitValue, name: "Bad.EmitValue", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :a {
            emit BadSignals, :created, values: [nope: 1]
        }
    }
}

resource! {
    pub BadEmitAttribute, name: "Bad.EmitAttribute", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :a {
            emit BadSignals, :created, fields: [title: :nope]
        }
    }
}

resource! {
    pub BadEmitRequired, name: "Bad.EmitRequired", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :a {
            emit BadSignals, :needs_more
        }
    }
}

resource! {
    pub BadEmitRequiredGeneric, name: "Bad.EmitRequiredGeneric", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :a {
            emit BadSignals, :needs_more, values: [id: 1]
        }
    }
}

resource! {
    pub BadEmitFine, name: "Bad.EmitFine", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
        create :a {
            emit BadSignals, :needs_more, values: [reason: "x"]
        }
    }
}

resource! {
    pub BadListener0, name: "Bad.Listener0", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :nope, :handle
        }
    }
}

resource! {
    pub BadListener1, name: "Bad.Listener1", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :nope
        }
    }
}

resource! {
    pub BadListener2, name: "Bad.Listener2", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :x, action: :nope
        }
    }
}

resource! {
    pub BadListener3, name: "Bad.Listener3", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :read
        }
    }
}

resource! {
    pub BadListener4, name: "Bad.Listener4", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :other
        }
    }
}

resource! {
    pub BadListener5, name: "Bad.Listener5", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :handle, inputs: [a: :b]
        }
    }
}

resource! {
    pub BadListener6, name: "Bad.Listener6", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :handle, args: [a: :b]
        }
    }
}

resource! {
    pub BadListener7, name: "Bad.Listener7", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :handle, get_by: [a: :b]
        }
    }
}

resource! {
    pub BadListener8, name: "Bad.Listener8", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :handle, read_action: :read
        }
    }
}

resource! {
    pub BadListener9, name: "Bad.Listener9", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :handle, batch?: true
        }
    }
}

resource! {
    pub BadListener10, name: "Bad.Listener10", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :create, batch?: true
        }
    }
}

resource! {
    pub BadListener11, name: "Bad.Listener11", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :create, argument: :a
        }
    }
}

resource! {
    pub BadListener12, name: "Bad.Listener12", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :create, inputs: [nope: :title]
        }
    }
}

resource! {
    pub BadListener13, name: "Bad.Listener13", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :create, inputs: [title: :nope]
        }
    }
}

resource! {
    pub BadListener14, name: "Bad.Listener14", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :create, read_action: :read
        }
    }
}

resource! {
    pub BadListener15, name: "Bad.Listener15", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :create, get_by: [id: :id]
        }
    }
}

resource! {
    pub BadListener16, name: "Bad.Listener16", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :update, read_action: :nope
        }
    }
}

resource! {
    pub BadListener17, name: "Bad.Listener17", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :update, read_action: :create
        }
    }
}

resource! {
    pub BadListener18, name: "Bad.Listener18", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :update, args: [nope: :id]
        }
    }
}

resource! {
    pub BadListener19, name: "Bad.Listener19", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :update, get_by: [nope: :id]
        }
    }
}

resource! {
    pub BadListener20, name: "Bad.Listener20", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :update, get_by: [id: :nope]
        }
    }
}

resource! {
    pub BadListener21, name: "Bad.Listener21", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :update, read_action: :search, args: [text: :nope]
        }
    }
}

resource! {
    pub BadListener22, name: "Bad.Listener22", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :handle
            on :committed, :handle
        }
    }
}

resource! {
    pub BadListener23, name: "Bad.Listener23", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read, create: [:title], update: [:title]]
        read :search {
            argument :text, :string
        }
        action :handle, :string {
            argument :signal, :struct
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :other, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from BadSignals {
            on :created, :update, get_by: [id: :id], inputs: [title: :title]
        }
    }
}

resource! {
    pub BadListenerNoRead, name: "Bad.ListenerNoRead", domain: BadDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        update :update, accept: [:title]
    }
    signals_in {
        from BadSignals {
            on :created, :update
        }
    }
}

resource! {
    pub BadLonely, name: "Bad.Lonely", domain: BadOtherDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
}

domain! {
    pub BadOtherDomain, name: "Bad.OtherDomain", validate_config_inclusion?: false;
    resources {
    }
}

domain! {
    pub BadEmbedDomain, name: "Bad.EmbedDomain", validate_config_inclusion?: false;
    resources {
        resource BadEmbedded
    }
}

resource! {
    pub BadInDomain, name: "Bad.InDomain", data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    relationships {
        belongs_to :other, BadNotInDomain
        many_to_many :tags, BadNotInDomain, through: BadJoinNotInDomain, source_attribute_on_join_resource: :a_id, destination_attribute_on_join_resource: :b_id
    }
    actions {
        defaults [:read, create: :*]
    }
}

resource! {
    pub BadNotInDomain, name: "Bad.NotInDomain", data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
}

resource! {
    pub BadJoinNotInDomain, name: "Bad.JoinNotInDomain", data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a_id, :uuid
        attribute :b_id, :uuid
    }
}

domain! {
    pub BadRelatedDomain, name: "Bad.RelatedDomain", validate_config_inclusion?: false;
    resources {
        resource BadInDomain
    }
}

domain! {
    pub BadInterfaceDomain, name: "Bad.InterfaceDomain", validate_config_inclusion?: false;
    resources {
        resource BadTag {
            define :create_tag, action: :create, args: [:nope]
            define :read_tags, action: :read
        }
    }
}

domain! {
    pub BadInterfaceDomainCalculation, name: "Bad.InterfaceDomainCalculation", validate_config_inclusion?: false;
    resources {
        allow_unregistered? true
        resource BadAuthor {
            define_calculation :shout, args: [:nope]
        }
    }
}

domain! {
    pub BadPolicyDomain, name: "Bad.PolicyDomain", validate_config_inclusion?: false, authorizers: [::ash::policy::PolicyAuthorizer];
    policies {
        policy always() {
            authorize_if always()
        }
    }
    resources {
        allow_unregistered? true
        resource BadTag
        resource BadPost
    }
}

