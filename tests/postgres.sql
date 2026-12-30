-- Run with the isolated database owner after migration, never against a live database.
BEGIN;
INSERT INTO users(github_id,login) VALUES(20,'a'),(21,'b');
INSERT INTO user_keys(user_id,version,wrapped_key,kms_ref,active)
 SELECT id,1,'wrapped','fixture',true FROM users WHERE github_id IN (20,21);
INSERT INTO quota_groups(user_id,provider,scope_ref)
 SELECT id,'groq','group' FROM users WHERE github_id IN (20,21);
INSERT INTO audit_log(user_id,event,correlation_id) SELECT id,'login',gen_random_uuid() FROM users WHERE github_id=20;
DO $$
DECLARE a bigint; b bigint;
BEGIN
 SELECT id INTO a FROM users WHERE github_id=20;
 SELECT id INTO b FROM quota_groups WHERE user_id<>a LIMIT 1;
 BEGIN
  INSERT INTO user_providers(user_id,provider,group_id,mode,label,secret_enc,nonce,key_version,status)
  VALUES(a,'groq',b,'api_key','fixture','fake','012345678901',1,'connected');
  RAISE EXCEPTION 'cross-tenant insert was accepted';
 EXCEPTION WHEN foreign_key_violation THEN NULL;
 END;
END $$;
CREATE ROLE relay_reader NOLOGIN;
GRANT USAGE ON SCHEMA public TO relay_reader;
GRANT SELECT ON users,quota_groups TO relay_reader;
SELECT set_config('app.user_id',(SELECT id::text FROM users WHERE github_id=20),true);
SET LOCAL ROLE relay_reader;
DO $$ BEGIN
 IF (SELECT count(*) FROM users)<>1 OR (SELECT count(*) FROM quota_groups)<>1 THEN RAISE EXCEPTION 'rls'; END IF;
END $$;
RESET ROLE;
DELETE FROM users WHERE github_id=20;
DO $$ BEGIN
 IF EXISTS(SELECT FROM user_keys WHERE user_id=app_user_id()) OR NOT EXISTS(SELECT FROM audit_log WHERE event='login' AND user_id IS NULL AND correlation_id IS NULL) THEN RAISE EXCEPTION 'delete'; END IF;
END $$;
ROLLBACK;
