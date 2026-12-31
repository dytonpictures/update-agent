begin;
do $$
declare
  a text := 'winget:0x80070005';
  b text := 'windows:0x80070005';
  auftrag jsonb;
  neu jsonb;
begin
  assert not has_function_privilege('anon','public.ua_abholen()', 'EXECUTE');
  assert not has_function_privilege('authenticated','public.ua_eingang(text,text,text,text)', 'EXECUTE');
  assert not has_schema_privilege('anon','ua_privat','USAGE');
  assert has_function_privilege('service_role','public.ua_zuordnen(uuid,bigint)','EXECUTE');
  assert public.ua_eingang(repeat('1',64),repeat('a',64),a,'alt');
  update ua_privat.berichte set eingang = now() - interval '721 hours';
  assert public.ua_eingang(repeat('2',64),repeat('b',64),a,'zweite');
  assert public.ua_eingang(repeat('2',64),repeat('b',64),a,'zweite');
  assert public.ua_eingang(repeat('3',64),repeat('b',64),a,'gleiche Kennung');
  assert public.ua_eingang(repeat('4',64),repeat('c',64),a,'dritte');
  assert public.ua_eingang(repeat('5',64),repeat('d',64),b,'andere Quelle');
  assert public.ua_abholen() is null;
  assert (select count(*) from ua_privat.berichte) = 4;
  assert public.ua_eingang(repeat('6',64),repeat('d',64),a,'neu');
  auftrag := public.ua_abholen();
  assert auftrag->>'gruppe' = a and auftrag->>'kennungen' = '3' and auftrag->>'meldungen' = '4';
  assert not (auftrag ? 'bericht') and not (auftrag ? 'kennung');
  assert public.ua_abholen() is null;
  update ua_privat.gruppen set reserviert = now() - interval '21 minutes';
  neu := public.ua_abholen();
  assert neu->>'ticket' <> auftrag->>'ticket';
  assert not public.ua_zuordnen((auftrag->>'ticket')::uuid,42);
  assert public.ua_zuordnen((neu->>'ticket')::uuid,42);
  assert public.ua_zuordnen((neu->>'ticket')::uuid,42);
  assert not public.ua_zuordnen((neu->>'ticket')::uuid,43);
  assert public.ua_eingang(repeat('7',64),repeat('e',64),a,'weiterer Fehler');
  assert public.ua_abholen() is null;
  for i in 1..10 loop
    assert public.ua_eingang(lpad(i::text,64,'0'),repeat('f',64),null,'ohne Zuordnung');
  end loop;
  assert not public.ua_eingang(repeat('9',64),repeat('f',64),null,'Limit');
end $$;
rollback;
